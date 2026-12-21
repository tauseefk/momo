//! One request per connection. Length-prefix every frame so a disconnected
//! writer cannot accidentally commit a valid prefix of a JSONL batch.

use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    os::unix::{
        fs::{DirBuilderExt as _, FileTypeExt as _, MetadataExt as _, symlink},
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context as _, Result, ensure};
use async_io::Async;
use gpui::{App, AppContext as _, Context, Subscription, Task, WeakEntity};
use rustix::fs::{StatVfsMountFlags, statvfs};
use serde::{Deserialize, Serialize};

pub use crate::paint::collaboration::Snapshot;
use crate::{
    document::{Batch, format::MAX_BYTES, stream},
    paint::Paint,
};

#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Inspect { png: bool },
    Draw { revision: String },
}

/// Return the per-user command path and whether this call created the link.
///
/// # Errors
/// Never replace another command or link to a temporary, read-only disk image.
pub fn install_cli() -> Result<(PathBuf, bool)> {
    let dir = std::env::home_dir()
        .context("Missing home directory")?
        .join(".local/bin");
    let link = dir.join("momo");
    let target = std::env::current_exe()?.canonicalize()?;
    if fs::read_link(&link).is_ok_and(|path| path == target) {
        return Ok((link, false));
    }
    ensure!(
        !statvfs(&target)?.f_flag.contains(StatVfsMountFlags::RDONLY),
        "Copy Momo Post to Applications, reopen it and turn sharing on again."
    );
    fs::create_dir_all(dir)?;
    match symlink(target, &link) {
        Ok(()) => Ok((link, true)),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            anyhow::bail!("~/.local/bin/momo is already in use.");
        }
        Err(error) => Err(error.into()),
    }
}

fn directory(create: bool) -> Result<PathBuf> {
    let path = std::env::home_dir()
        .context("Missing home directory")?
        .join(".momo");
    if create {
        fs::DirBuilder::new()
            .mode(0o700)
            .recursive(true)
            .create(&path)?;
    }
    let info = fs::symlink_metadata(&path)?;
    ensure!(
        info.is_dir()
            && info.uid() == rustix::process::geteuid().as_raw()
            && info.mode() & 0o777 == 0o700,
        "{} must be a private directory owned by you (mode 700)",
        path.display()
    );
    Ok(path)
}

fn configure(socket: &UnixStream) -> Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(Duration::from_secs(10)))?;
    socket.set_write_timeout(Some(Duration::from_secs(10)))?;
    Ok(())
}

fn write_frame(socket: &mut UnixStream, data: &[u8]) -> Result<()> {
    socket.write_all(&u32::try_from(data.len())?.to_be_bytes())?;
    socket.write_all(data)?;
    Ok(())
}

fn read_frame(socket: &mut UnixStream, limit: usize) -> Result<Vec<u8>> {
    let mut size = [0; 4];
    socket.read_exact(&mut size)?;
    let len = u32::from_be_bytes(size) as usize;
    ensure!(len <= limit, "Frame exceeds {limit} bytes");
    let mut data = vec![0; len];
    socket.read_exact(&mut data)?;
    Ok(data)
}

fn request(header: &Request, body: Option<&[u8]>) -> Result<Snapshot> {
    let mut socket = directory(false)
        .and_then(|dir| Ok(UnixStream::connect(dir.join("editor.sock"))?))
        .context("Cannot reach Momo Post. Click the gray robot next to the Load folder in the toolbar, or run `momo --collaborate`.")?;
    configure(&socket)?;
    write_frame(&mut socket, &serde_json::to_vec(header)?)?;
    if let Some(bytes) = body {
        write_frame(&mut socket, bytes)?;
    }
    let status: Result<(), String> = serde_json::from_slice(&read_frame(&mut socket, MAX_BYTES)?)?;
    status.map_err(anyhow::Error::msg)?;
    Ok(Snapshot {
        json: read_frame(&mut socket, MAX_BYTES * 2)?,
        png: read_frame(&mut socket, MAX_BYTES)?,
    })
}

/// # Errors
/// Returns connection, editor or snapshot errors.
pub fn inspect(png: bool) -> Result<Snapshot> {
    request(&Request::Inspect { png }, None)
}

/// # Errors
/// Returns connection errors or the reason the editor rejected this batch.
pub fn draw(revision: String, bytes: &[u8]) -> Result<Vec<u8>> {
    ensure!(bytes.len() <= MAX_BYTES, "stream exceeds 16 MiB");
    Ok(request(&Request::Draw { revision }, Some(bytes))?.json)
}

enum Operation {
    Inspect(bool),
    Draw(String, Batch),
}

impl Operation {
    fn run(self, paint: &mut Paint, cx: &mut Context<Paint>) -> Result<Task<Result<Snapshot>>> {
        match self {
            Self::Inspect(png) => paint.inspect(png, cx),
            Self::Draw(revision, batch) => {
                let next = paint.submit(&revision, batch, cx)?;
                Ok(Task::ready(Ok(Snapshot {
                    json: serde_json::to_vec(&serde_json::json!({"revision": next}))?,
                    png: Vec::new(),
                })))
            }
        }
    }
}

fn receive(socket: &mut UnixStream) -> Result<Operation> {
    configure(socket)?;
    Ok(match serde_json::from_slice(&read_frame(socket, 1024)?)? {
        Request::Inspect { png } => Operation::Inspect(png),
        Request::Draw { revision } => {
            Operation::Draw(revision, stream::decode(&read_frame(socket, MAX_BYTES)?)?)
        }
    })
}

fn respond(mut socket: UnixStream, result: Result<Snapshot>) -> Result<()> {
    let status = result
        .as_ref()
        .map(|_| ())
        .map_err(|error| format!("{error:#}"));
    write_frame(&mut socket, &serde_json::to_vec(&status)?)?;
    if let Ok(data) = result {
        write_frame(&mut socket, &data.json)?;
        write_frame(&mut socket, &data.png)?;
    }
    Ok(())
}

pub struct Server {
    listener: Async<UnixListener>,
    socket: SocketFile,
}

struct SocketFile {
    path: PathBuf,
    _lock: File,
}

impl Server {
    /// # Errors
    /// Refuse to share an insecure directory or replace another live editor.
    pub fn bind() -> Result<Self> {
        Self::bind_in(&directory(true)?)
    }

    fn bind_in(dir: &Path) -> Result<Self> {
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("editor.lock"))?;
        lock.try_lock()
            .context("Another Momo Post editor is already sharing its canvas")?;
        let path = dir.join("editor.sock");
        match fs::symlink_metadata(&path) {
            Ok(info) if info.file_type().is_socket() => fs::remove_file(&path)?,
            Ok(_) => anyhow::bail!("Refusing to replace {}", path.display()),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
        let listener = Async::<UnixListener>::bind(&path)?;
        Ok(Self {
            listener,
            socket: SocketFile { path, _lock: lock },
        })
    }

    pub(crate) fn serve(self, editor: WeakEntity<Paint>, cx: &App) -> Subscription {
        let task = cx.spawn(async move |cx| {
            // Serialize clients to bound memory and keep the revision check and edit together.
            loop {
                let (mut socket, _) = match self.listener.read_with(UnixListener::accept).await {
                    Ok(client) => client,
                    Err(error) => {
                        let _ =
                            editor.update(cx, |paint, cx| paint.collaboration_failed(&error, cx));
                        break;
                    }
                };
                let (socket, operation) = cx
                    .background_spawn(async move {
                        let op = receive(&mut socket);
                        (socket, op)
                    })
                    .await;
                let result = match editor
                    .update(cx, |paint, cx| operation?.run(paint, cx))
                    .flatten()
                {
                    Ok(task) => task.await,
                    Err(error) => Err(error),
                };
                // The client may have disconnected. A failed reply must not stop the listener.
                let _ = cx
                    .background_spawn(async move { respond(socket, result) })
                    .await;
            }
        });
        // Task cancellation prevents pending requests from reaching Paint. Keep ownership
        // of the path and lock here so a new session can bind before the executor runs.
        Subscription::new(move || drop((task, self.socket)))
    }
}

impl Drop for SocketFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_lock_owner_may_replace_a_stale_socket() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("editor.sock");
        drop(UnixListener::bind(&path)?);
        let server = Server::bind_in(dir.path())?;
        assert!(Server::bind_in(dir.path()).is_err());
        UnixStream::connect(&path)?;
        drop(server);
        assert!(!path.exists());
        fs::write(&path, "keep")?;
        assert!(Server::bind_in(dir.path()).is_err());
        assert_eq!(fs::read_to_string(path)?, "keep");
        Ok(())
    }

    #[gpui::test]
    fn stopping_allows_immediate_restart_without_late_cleanup(cx: &gpui::TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("editor.sock");
        let server = Server::bind_in(dir.path()).unwrap();
        let sharing = cx.update(|cx| server.serve(WeakEntity::new_invalid(), cx));
        cx.run_until_parked();
        drop(sharing);
        assert!(UnixStream::connect(&path).is_err());
        let _next = Server::bind_in(dir.path()).unwrap();
        cx.run_until_parked();
        UnixStream::connect(path).unwrap();
    }

    #[test]
    fn disconnected_client_cannot_commit_a_partial_stream() -> Result<()> {
        let (mut client, mut server) = UnixStream::pair()?;
        write_frame(&mut client, br#"{"op":"draw","revision":"a"}"#)?;
        client.write_all(&40_u32.to_be_bytes())?;
        client.write_all(br#"{"op":"clear"}"#)?;
        drop(client);
        assert!(receive(&mut server).is_err());
        Ok(())
    }
}
