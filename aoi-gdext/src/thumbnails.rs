use crate::{
    media::{self, Sprite},
    registry::Reader,
};
use aoi_core::{adapter::Result, blueprint::MediaId, streamer::Source};
use std::{
    collections::{HashMap, hash_map::Entry},
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread::{self, JoinHandle},
};

type Reply = std::result::Result<Sprite, String>;
struct Job {
    id: MediaId,
    source: Source,
    reply: Sender<Reply>,
}

// CPU decoding runs off the Godot thread. Each policy generation owns
// its reply channels, so old pixels can never reach a new texture.
pub struct Queue {
    jobs: Option<Sender<Job>>,
    worker: Option<JoinHandle<()>>,
    waiting: HashMap<MediaId, Receiver<Reply>>,
}
impl Queue {
    pub fn new(read: Reader) -> Result<Self> {
        let (jobs, requests) = mpsc::channel::<Job>();
        let worker = thread::Builder::new().spawn(move || {
            for job in requests {
                let result = media::decode(&read, &job.id, job.source).map_err(|e| e.to_string());
                let _ = job.reply.send(result);
            }
        })?;
        Ok(Self {
            jobs: Some(jobs),
            worker: Some(worker),
            waiting: HashMap::new(),
        })
    }
    pub fn clear(&mut self) {
        self.waiting.clear()
    }
    pub fn poll(&mut self, id: MediaId, source: impl FnOnce() -> Source) -> Result<Option<Sprite>> {
        match self.waiting.entry(id) {
            Entry::Vacant(entry) => {
                let (reply, rx) = mpsc::channel();
                self.jobs
                    .as_ref()
                    .ok_or("closed thumbnail queue")?
                    .send(Job {
                        id: entry.key().clone(),
                        source: source(),
                        reply,
                    })?;
                entry.insert(rx);
                Ok(None)
            }
            Entry::Occupied(entry) => {
                let result = entry.get().try_recv();
                if matches!(result, Err(TryRecvError::Empty)) {
                    return Ok(None);
                }
                entry.remove();
                Ok(Some(result??))
            }
        }
    }
}
impl Drop for Queue {
    fn drop(&mut self) {
        self.jobs.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
