//! Telling the agent what each app is really called and who makes it.
//!
//! Usage reports carry only an app's key (its path), so the agent would know
//! "chrome.exe" and nothing else. The first time a run of the helper sees an
//! app in front, it queues the app's own name and publisher (read by the
//! tracker from the executable) and sends them with
//! `RegisterDiscoveredApps` on a short side connection, which is also what
//! lets the agent sort an app by its publisher
//! (docs/adr/0007-app-categorization.md).

use std::collections::HashSet;

use st_core::model::AppKey;
use st_ipc::{transport, DiscoveredAppDto, Request, Response, PIPE_NAME};

/// Remembers which apps this run has already announced.
#[derive(Default)]
pub struct Announcer {
    seen: HashSet<AppKey>,
    pending: Vec<DiscoveredAppDto>,
}

impl Announcer {
    /// Queue an app the first time it is seen; later sightings do nothing.
    pub fn saw(&mut self, key: &AppKey, display_name: &str, publisher: Option<&str>) {
        if self.seen.contains(key) {
            return;
        }
        self.seen.insert(key.clone());
        self.pending.push(DiscoveredAppDto {
            key: key.clone(),
            display_name: display_name.to_string(),
            publisher: publisher.map(str::to_string),
        });
    }

    /// The apps waiting to be sent, emptying the queue.
    pub fn take(&mut self) -> Vec<DiscoveredAppDto> {
        std::mem::take(&mut self.pending)
    }
}

/// Send apps to the agent on a connection of their own, off the sampling
/// thread. Failures are logged and dropped: the next run announces again.
pub fn send_in_background(apps: Vec<DiscoveredAppDto>) {
    if apps.is_empty() {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("announce".into())
        .spawn(move || register_apps(apps));
    if let Err(e) = spawned {
        tracing::debug!(error = %e, "could not start the app announcement thread");
    }
}

/// One `RegisterDiscoveredApps` exchange on a fresh connection.
pub fn register_apps(apps: Vec<DiscoveredAppDto>) {
    let count = apps.len();
    let mut stream = match transport::client_connect(PIPE_NAME) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "could not connect to the agent to register apps");
            return;
        }
    };
    if let Err(e) = st_ipc::write_message(&mut stream, &Request::RegisterDiscoveredApps { apps }) {
        tracing::warn!(error = %e, "failed to send apps to the agent");
        return;
    }
    match st_ipc::read_message::<_, Response>(&mut stream) {
        Ok(Response::Accepted { .. }) => tracing::debug!(count, "agent accepted apps"),
        Ok(other) => tracing::warn!(response = ?other, "unexpected response to registered apps"),
        Err(e) => tracing::warn!(error = %e, "error reading the response to registered apps"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_app_is_announced_once_per_run() {
        let mut a = Announcer::default();
        let chrome = AppKey::windows_exe("C:\\x\\chrome.exe");
        a.saw(&chrome, "Google Chrome", Some("Google LLC"));
        a.saw(&chrome, "Google Chrome", Some("Google LLC"));
        let sent = a.take();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].display_name, "Google Chrome");
        assert_eq!(sent[0].publisher.as_deref(), Some("Google LLC"));
        a.saw(&chrome, "Google Chrome", None);
        assert!(a.take().is_empty(), "already announced this run");
    }
}
