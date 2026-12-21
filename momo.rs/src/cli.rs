use std::{
    env,
    fs::{self, File},
    io::{self, Read, Write},
    path::PathBuf,
};

use anyhow::{Context as _, Result};
use clap::{ArgMatches, Command, arg, value_parser};
use momo::{collaboration, document::format::MAX_BYTES};

const WORKFLOW: &str = "Open a private editor with `momo`. To collaborate:
  1. Click the gray robot next to the Load folder in the toolbar, or launch
     `momo --collaborate`. The robot turns pink while sharing. Only one window
     can be shared. Any process running as you can read or change its stamp,
     including stamps you open later. Click the robot again or close the
     window to stop sharing.
  2. In another terminal, run `momo inspect --json --png before.png`.
  3. When collaborating, draw and replay progressively in the running editor
     so the user can watch. Send small batches and use one JSONL group_id
     per drawing, as shown in `momo draw --help`.
     If sharing stops, stop drawing. Never reconnect automatically.
  4. Check the result with `momo inspect --png after.png`. Save the stamp in
     the editor to keep it.

Turning on the robot links the app's CLI at ~/.local/bin/momo. Turning
sharing off keeps the link. Momo leaves shell profiles untouched.
If ~/.local/bin isn't on PATH, agents can invoke the full path directly:
  ~/.local/bin/momo inspect --json";

const INSPECT: &str = "Use --json and --png together to capture one revision. JSON includes the
revision token, the editable .momo document, the opening [left, top, width,
height], ink colors, tip diameters, tools and available border IDs. The PNG
shows the stamp without the editor, regardless of pan and zoom.

Example: momo inspect --json --png stamp.png > inspection.json";

const DRAW: &str = r##"Draw and replay progressively in the running editor so the user can watch.
Each call reads a whole file or stdin to EOF before applying one batch.
Send small batches in separate calls, about 50-100 ms apart. Start with
the inspected revision, then use the revision each call returns.

Stop on error. If sharing stops or the connection drops, never reconnect
automatically. The last batch may already be visible. If the revision is
stale, inspect the stamp and adapt to the user's edits before continuing.

Use UTF-8 JSON Lines, one command per line. Commands run in order on the
current artwork. Omit version for v1, or use "version":1 on each line.
Do not include comments, blank lines or an array.

Choose a fresh group_id for each drawing and put it on every JSONL command.
Use 1-64 ASCII letters, digits, hyphens or underscores. All IDs in a batch
must match. Consecutive batches with the same ID share one undo/redo step.
Without an ID, each call has its own undo step. The group ends when you
change or omit the ID, or the user edits, saves, undoes, redoes or stops
sharing.

Coordinates are [x,y] in stamp pixels, measured right and down from the top
left. The stamp is 1248 x 1008. Keep x in [0,1248) and y in [0,1008). Ink
is visible inside [76,1172) x [76,932). Use one point for a dot or more for
connected straight segments. Sample curves yourself. Diameter is in pixels,
greater than 0 and at most 1248. The editor tips are 8, 18 and 40.

Example art.jsonl (one undo step):
  {"op":"stroke","group_id":"line-1","ink":"#F15F72","diameter":18,"points":[[300,420],[900,420]]}
  {"op":"erase","group_id":"line-1","diameter":40,"points":[[600,420]]}

Other commands:
  {"op":"border","id":"hearts-v1"}
  {"op":"clear"}
Use #RRGGBB for ink. Erasing reveals paper. Clear removes ALL strokes,
including the user's work, and keeps the border. Inspect for available IDs.
Limits: 16 MiB and 16,384 commands per batch; 16,384 strokes and 500,000
points per stamp.

Replay art.jsonl one command at a time (bash or zsh, jq):
  (
    set -eo pipefail
    rev=$(momo inspect --json | jq -er .revision)
    while IFS= read -r cmd || [ -n "$cmd" ]; do
      rev=$(momo draw --revision "$rev" <<< "$cmd" | jq -er .revision)
      sleep 0.08
    done < art.jsonl
  )

For instant replay, run `momo draw --revision "$rev" art.jsonl`.
An invalid batch changes nothing. Earlier successful batches stay visible."##;

pub fn command() -> Command {
    Command::new("momo")
        .version(env!("CARGO_PKG_VERSION"))
        .about("Open Momo Post or work on a running editor's stamp")
        .after_long_help(WORKFLOW)
        .args_conflicts_with_subcommands(true)
        .arg(arg!(--assets <DIR> "Load editor assets from this directory").value_parser(value_parser!(PathBuf)))
        .arg(arg!(--collaborate "Start with local collaboration on so processes under your account can inspect and edit this window"))
        .subcommand(Command::new("inspect")
            .about("Read the shared stamp and its revision")
            .after_long_help(INSPECT)
            .arg(arg!(--json "Print the document and revision to stdout (default unless --png is used)"))
            .arg(arg!(--png <FILE> "Save a full-resolution image of the same revision").value_parser(value_parser!(PathBuf))))
        .subcommand(Command::new("draw")
            .about("Draw on the shared stamp in small JSONL batches")
            .after_long_help(DRAW)
            .arg(arg!(--revision <TOKEN> "Revision from momo inspect --json or the previous draw").required(true))
            .arg(arg!([FILE] "Read commands from FILE instead of stdin").value_parser(value_parser!(PathBuf))))
        .subcommand(Command::new("install-cli")
            .about("Link this executable to ~/.local/bin/momo without overwriting other files"))
}

fn install() -> Result<()> {
    let (link, _) = collaboration::install_cli()?;
    println!("Installed {}", link.display());
    if !env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .any(|entry| Some(entry.as_path()) == link.parent())
    {
        println!("Run ~/.local/bin/momo --help directly. Momo leaves shell profiles untouched.");
    }
    Ok(())
}

pub fn run(name: &str, mut args: ArgMatches) -> Result<()> {
    let output = match name {
        "install-cli" => return install(),
        "inspect" => {
            let png = args.remove_one::<PathBuf>("png");
            let snapshot = collaboration::inspect(png.is_some())?;
            if let Some(path) = png {
                fs::write(&path, snapshot.png)
                    .with_context(|| format!("Cannot write {}", path.display()))?;
                if !args.get_flag("json") {
                    return Ok(());
                }
            }
            snapshot.json
        }
        "draw" => {
            let revision = args.remove_one("revision").expect("required by clap");
            let input: Box<dyn Read> = match args.remove_one::<PathBuf>("FILE") {
                Some(path) => Box::new(
                    File::open(&path).with_context(|| format!("Cannot open {}", path.display()))?,
                ),
                None => Box::new(io::stdin().lock()),
            };
            let mut bytes = Vec::new();
            input.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
            collaboration::draw(revision, &bytes)?
        }
        _ => unreachable!("clap only accepts known subcommands"),
    };
    let mut stdout = io::stdout().lock();
    stdout.write_all(&output)?;
    writeln!(stdout)?;
    Ok(())
}
