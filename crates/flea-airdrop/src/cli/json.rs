use std::io::{self, BufRead, Write};
use std::sync::{LazyLock, Mutex};

use serde::Deserialize;
use serde_json::Value;
use tokio::sync::mpsc;

static OUT: LazyLock<Mutex<io::BufWriter<io::Stdout>>> =
    LazyLock::new(|| Mutex::new(io::BufWriter::new(io::stdout())));

pub fn emit(value: Value) -> io::Result<()> {
    let mut out = OUT
        .lock()
        .map_err(|_| io::Error::other("Unable to lock AirDrop output."))?;
    serde_json::to_writer(&mut *out, &value)?;
    out.write_all(b"\n")?;
    out.flush()
}

#[derive(Deserialize)]
pub struct Decision {
    pub id: u64,
    pub accept: bool,
}

pub fn decisions() -> mpsc::Receiver<Decision> {
    let (tx, rx) = mpsc::channel(16);
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        let mut line = Vec::with_capacity(256);
        loop {
            match read_line(&mut input, &mut line) {
                Ok(false) | Err(_) => return,
                Ok(true) => match serde_json::from_slice(&line) {
                    Ok(decision) => {
                        if tx.blocking_send(decision).is_err() {
                            return;
                        }
                    }
                    Err(_) => eprintln!("flea-airdrop: invalid approval line"),
                },
            }
        }
    });
    rx
}

fn read_line(input: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<bool> {
    const MAX: usize = 4096;
    line.clear();
    let mut overflow = false;
    loop {
        let available = input.fill_buf()?;
        if available.is_empty() {
            return Ok(overflow || !line.is_empty());
        }
        let newline = available.iter().position(|&byte| byte == b'\n');
        let taken = newline.map_or(available.len(), |pos| pos + 1);
        if !overflow && line.len() + taken <= MAX {
            line.extend_from_slice(&available[..taken]);
        } else {
            overflow = true;
            line.clear();
        }
        input.consume(taken);
        if newline.is_some() {
            return Ok(true);
        }
    }
}
