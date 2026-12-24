//! Hands a file that was opened from the desktop to the OpenShow that is
//! already running, instead of starting a second one in front of it.

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

/// In the folder of the library, which only its owner can read.
const FILE: &str = "running.json";
/// Longer than this no program on the same computer takes to answer.
const PATIENCE: Duration = Duration::from_millis(1500);
const LONGEST: u64 = 64 << 10;
const YES: &str = "OpenShow";

#[derive(Serialize, Deserialize)]
struct Running {
    port: u16,
    /// Proves that whoever asks could read this file. Every user of the
    /// computer can reach the port.
    key: String,
}

#[derive(Serialize, Deserialize)]
struct Request {
    key: String,
    /// Without a file this only asks whether anyone is there.
    open: Option<PathBuf>,
}

/// Gives `file` to a running OpenShow. Returns whether there was one.
pub fn hand_over(folder: &Path, file: &Path) -> bool {
    ask(folder, Some(file.to_owned())).is_ok()
}

fn ask(folder: &Path, open: Option<PathBuf>) -> Result<()> {
    let Running { port, key } = serde_json::from_slice(&fs::read(folder.join(FILE))?)?;
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut stream = TcpStream::connect_timeout(&address, PATIENCE)?;
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut request = serde_json::to_vec(&Request { key, open })?;
    request.push(b'\n');
    stream.write_all(&request)?;
    let mut answer = String::new();
    BufReader::new(stream.take(LONGEST)).read_line(&mut answer)?;
    ensure!(answer.trim_end() == YES, "another program answered");
    Ok(())
}

/// Receives the files that later starts are given. The first OpenShow gets
/// them; `None` if this is not the first one.
pub fn listen(folder: &Path) -> Result<Option<async_channel::Receiver<PathBuf>>> {
    if ask(folder, None).is_ok() {
        return Ok(None);
    }
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let key = uuid::Uuid::new_v4().to_string();
    let running = Running { port: listener.local_addr()?.port(), key: key.clone() };
    write_privately(&folder.join(FILE), &serde_json::to_vec(&running)?)?;
    let (sender, receiver) = async_channel::unbounded();
    thread::Builder::new().name("open-files".into()).spawn(move || {
        for stream in listener.incoming() {
            // Someone who says nothing must not keep the others waiting for
            // long, and a failed request is only a file that is not opened.
            let Ok(request) = stream.map_err(Into::into).and_then(|stream| answer(stream, &key))
            else {
                continue;
            };
            if request.is_some_and(|file| sender.send_blocking(file).is_err()) {
                break;
            }
        }
    })?;
    Ok(Some(receiver))
}

fn answer(mut stream: TcpStream, key: &str) -> Result<Option<PathBuf>> {
    stream.set_read_timeout(Some(PATIENCE))?;
    stream.set_write_timeout(Some(PATIENCE))?;
    let mut request = Vec::new();
    BufReader::new((&stream).take(LONGEST)).read_until(b'\n', &mut request)?;
    let request: Request = serde_json::from_slice(&request)?;
    ensure!(request.key == key, "this request comes from someone else");
    ensure!(request.open.as_deref().is_none_or(Path::is_absolute), "nobody knows where that is");
    stream.write_all(format!("{YES}\n").as_bytes())?;
    Ok(request.open)
}

fn write_privately(path: &Path, contents: &[u8]) -> Result<()> {
    // A new file, as the rights of an old one would stay as they are.
    let _ = fs::remove_file(path);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file: File = options.open(path)?;
    file.write_all(contents)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let name = format!("openshow-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_file_reaches_the_one_that_runs() {
        let folder = folder("running");
        let file = folder.join("Kebaktian é.openshow");
        assert!(!hand_over(&folder, &file));
        let files = listen(&folder).unwrap().unwrap();
        assert!(hand_over(&folder, &file));
        assert_eq!(files.recv_blocking().unwrap(), file);
        // A second one leaves the files to the first.
        assert!(listen(&folder).unwrap().is_none());
        assert!(files.is_empty());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(folder.join(FILE)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn strangers_and_leftovers_are_ignored() {
        let folder = folder("strangers");
        let files = listen(&folder).unwrap().unwrap();
        let path = folder.join(FILE);
        let running: Running = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let wrong = Running { key: "guess".into(), ..running };
        fs::write(&path, serde_json::to_vec(&wrong).unwrap()).unwrap();
        assert!(!hand_over(&folder, Path::new("/tmp/a.openshow")));
        assert!(files.is_empty());
        // What a crash leaves behind: nobody is listening there any more.
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let gone = Running { port, key: String::new() };
        fs::write(&path, serde_json::to_vec(&gone).unwrap()).unwrap();
        assert!(!hand_over(&folder, Path::new("/tmp/a.openshow")));
        assert!(listen(&folder).unwrap().is_some());
        fs::remove_dir_all(&folder).unwrap();
    }
}
