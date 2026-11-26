mod gitops;
mod model;
mod runtime;
mod store;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

pub use gitops::is_git_repo;
pub use model::{display_argv, Command, ProviderKind, Receipt};
pub use store::{LaunchRecord, ThreadSnapshot};

use runtime::Host;
use store::Store;

pub fn product_name() -> &'static str {
    "Niubia"
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub revert_fail: bool,
    pub fail_new_after: Option<u32>,
    pub fail_prompt_after: Option<u32>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            revert_fail: false,
            fail_new_after: None,
            fail_prompt_after: None,
        }
    }
}

pub struct Core {
    store: Arc<Store>,
    host: Arc<Host>,
    worker: Mutex<Option<JoinHandle<()>>>,
    home: PathBuf,
    binaries: HashMap<ProviderKind, PathBuf>,
}

impl Core {
    pub fn open(
        home: impl Into<PathBuf>,
        binaries: HashMap<ProviderKind, PathBuf>,
    ) -> Result<Self, String> {
        Self::open_with(home, binaries, Settings::default())
    }

    pub fn open_with(
        home: impl Into<PathBuf>,
        binaries: HashMap<ProviderKind, PathBuf>,
        settings: Settings,
    ) -> Result<Self, String> {
        let home = home.into();
        std::fs::create_dir_all(&home).map_err(|err| err.to_string())?;
        let _ = std::fs::create_dir_all(home.join("profiles").join("antigravity"));
        let store = Store::open(&home)?;
        let host = Host::new(store.clone(), home.clone(), binaries.clone(), settings);
        let worker_store = store.clone();
        let worker_host = host.clone();
        let worker = std::thread::spawn(move || runtime::run_worker(worker_store, worker_host));
        Ok(Self {
            store,
            host,
            worker: Mutex::new(Some(worker)),
            home,
            binaries,
        })
    }

    pub fn submit(&self, command: Command) -> Receipt {
        self.store.submit(command, &self.binaries)
    }

    pub fn snapshot(&self, thread_id: &str) -> Option<ThreadSnapshot> {
        self.store.snapshot(thread_id)
    }

    pub fn launches(&self) -> Vec<LaunchRecord> {
        self.store.launches()
    }

    pub fn outbox_count(&self) -> i64 {
        self.store.outbox_count()
    }

    pub fn pending_jobs(&self) -> i64 {
        self.store.pending_jobs()
    }

    pub fn thread_count(&self) -> i64 {
        self.store.thread_count()
    }

    pub fn list_threads(&self) -> Vec<ThreadSnapshot> {
        self.store.list_threads()
    }

    pub fn get_kv(&self, key: &str) -> Option<String> {
        self.store.kv(key)
    }

    pub fn set_kv(&self, key: &str, value: &str) {
        self.store.set_kv(key, value);
    }

    pub fn terminal_output(&self) -> Option<String> {
        self.store.kv("terminal")
    }

    pub fn io_log(&self) -> PathBuf {
        self.home.join("io.log")
    }

    pub fn release_path(&self) -> PathBuf {
        self.home.join("release")
    }

    pub fn home(&self) -> &std::path::Path {
        &self.home
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        self.store.request_stop();
        self.host.retire_all();
        if let Some(handle) = self.worker.lock().expect("worker").take() {
            let _ = handle.join();
        }
        self.host.retire_all();
    }
}
