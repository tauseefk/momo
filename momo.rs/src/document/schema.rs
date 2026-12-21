use anyhow::{Result, ensure};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

type Migration = fn(&mut Map<String, Value>) -> Result<()>;

pub(super) struct Schema {
    pub name: &'static str,
    /// Append one step per version bump, starting with v1 → v2. Each step
    /// changes only the payload; the reader advances the version on success.
    pub migrations: &'static [Migration],
}

impl Schema {
    pub const fn version(&self) -> u64 {
        self.migrations.len() as u64 + 1
    }

    pub fn decode<T: DeserializeOwned>(&self, bytes: &[u8], version: u64) -> Result<T> {
        if version == self.version() {
            // Avoid building a JSON tree for current files with large point arrays.
            return Ok(serde_json::from_slice(bytes)?);
        }
        ensure!(
            (1..self.version()).contains(&version),
            "unsupported {} version {version}",
            self.name
        );
        let mut object: Map<String, Value> = serde_json::from_slice(bytes)?;
        let start = usize::try_from(version - 1)?;
        for (index, migrate) in self.migrations.iter().enumerate().skip(start) {
            migrate(&mut object)?;
            object.insert("version".into(), Value::from(index + 2));
        }
        Ok(serde_json::from_value(Value::Object(object))?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context as _;
    use serde::Deserialize;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Current {
        version: u64,
        points: Vec<[u16; 2]>,
    }

    // Exercise two upgrades without publishing a new stamp or command format.
    const SCHEMA: Schema = Schema {
        name: "test",
        migrations: &[
            |data| {
                let x = data.remove("x").context("missing x")?;
                let y = data.remove("y").context("missing y")?;
                data.insert("point".into(), Value::Array(vec![x, y]));
                Ok(())
            },
            |data| {
                ensure!(data["version"] == 2, "expected v2");
                let point = data.remove("point").context("missing point")?;
                data.insert("points".into(), Value::Array(vec![point]));
                Ok(())
            },
        ],
    };

    #[test]
    fn applies_only_the_remaining_steps_in_order() -> Result<()> {
        for (version, input) in [
            (1, r#"{"version":1,"x":43,"y":21}"#),
            (2, r#"{"version":2,"point":[43,21]}"#),
            (3, r#"{"version":3,"points":[[43,21]]}"#),
        ] {
            assert_eq!(
                SCHEMA.decode::<Current>(input.as_bytes(), version)?,
                Current {
                    version: 3,
                    points: vec![[43, 21]],
                }
            );
        }
        Ok(())
    }

    #[test]
    fn a_failed_step_or_invalid_result_rejects_the_input() {
        let missing = br#"{"version":1,"x":43}"#;
        assert_eq!(
            SCHEMA
                .decode::<Current>(missing, 1)
                .unwrap_err()
                .to_string(),
            "missing y"
        );
        let invalid = br#"{"version":2,"point":[43]}"#;
        assert!(SCHEMA.decode::<Current>(invalid, 2).is_err());
    }
}
