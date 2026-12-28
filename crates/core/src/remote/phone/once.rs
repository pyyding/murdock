use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use super::super::http::Response;

const KEPT: usize = 2000;

#[derive(Default)]
struct Slot {
    answer: Mutex<Option<Response>>,
    ready: Condvar,
}

#[derive(Default)]
struct Seen {
    slots: HashMap<String, (String, Arc<Slot>)>,
    order: VecDeque<String>,
    sent_before_restart: HashSet<String>,
    file: Option<PathBuf>,
}

#[derive(Default)]
pub struct Once(Mutex<Seen>);

impl Once {
    pub fn kept_in(file: PathBuf) -> Self {
        let all = std::fs::read_to_string(&file).unwrap_or_default();
        let lines: Vec<&str> = all.lines().collect();
        let last = &lines[lines.len().saturating_sub(KEPT)..];
        if last.len() < lines.len()
            && let Err(e) = std::fs::write(&file, last.join("\n") + "\n")
        {
            tracing::warn!(target: "murdock::remote", "{}: {e}", file.display());
        }
        let sent_before_restart = last.iter().map(|l| l.to_string()).collect();
        Once(Mutex::new(Seen { sent_before_restart, file: Some(file), ..Seen::default() }))
    }

    pub fn run(&self, who: &str, key: &str, body: &[u8], write: impl FnOnce() -> Response) -> Response {
        if key.trim().is_empty() {
            return Response::error(400, "a write needs a key");
        }
        let (id, digest) = (format!("{who}\0{key}"), super::super::hash(&String::from_utf8_lossy(body)));
        let (slot, mine) = {
            let mut seen = self.0.lock().unwrap_or_else(|e| e.into_inner());
            match seen.slots.get(&id) {
                Some((was, _)) if *was != digest => {
                    return Response::error(400, "this key was used for another write");
                }
                Some((_, slot)) => (slot.clone(), false),
                None if seen.sent_before_restart.contains(&super::super::hash(&id)) => {
                    return Response::unsure("the computer restarted before it could say how this ended");
                }
                None => {
                    if let Some(file) = &seen.file
                        && let Err(e) = note_down(file, &super::super::hash(&id))
                    {
                        tracing::warn!(target: "murdock::remote", "{}: {e}", file.display());
                    }
                    let slot = Arc::new(Slot::default());
                    seen.slots.insert(id.clone(), (digest, slot.clone()));
                    seen.order.push_back(id);
                    seen.forget_old();
                    (slot, true)
                }
            }
        };
        if mine {
            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(write))
                .unwrap_or_else(|_| Response::unsure("it stopped unexpectedly"));
            *slot.answer.lock().unwrap_or_else(|e| e.into_inner()) = Some(out.clone());
            slot.ready.notify_all();
            return out;
        }
        let mut answer = slot.answer.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(a) = answer.as_ref() {
                return a.clone();
            }
            answer = slot.ready.wait(answer).unwrap_or_else(|e| e.into_inner());
        }
    }
}

fn note_down(file: &Path, id: &str) -> std::io::Result<()> {
    writeln!(std::fs::OpenOptions::new().create(true).append(true).open(file)?, "{id}")
}

impl Seen {
    fn forget_old(&mut self) {
        let mut at = 0;
        while self.order.len() > KEPT && at < self.order.len() {
            let done = self
                .slots
                .get(&self.order[at])
                .is_none_or(|(_, s)| s.answer.lock().unwrap_or_else(|e| e.into_inner()).is_some());
            match done {
                true => {
                    if let Some(k) = self.order.remove(at) {
                        self.slots.remove(&k);
                    }
                }
                false => at += 1,
            }
        }
    }
}
