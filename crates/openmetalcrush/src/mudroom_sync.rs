//! The Mudroom Events HTTP client (`oms`): a small background thread talks to the Mudroom server
//! (`OpenMTM2-Server/mudroom`) over HTTP JSON with ureq, and the main thread applies its answers between frames.
//! Offline or when the server is down the wall stays usable with its local fixtures and own events; the next visit
//! tries again.

use crossbeam_channel::{unbounded, Receiver, Sender};
use omc_rules::mudroom::MudroomEvent;
use serde_json::{json, Value};
use std::time::Duration;

/// A job for the background thread.
#[derive(Debug, Clone)]
pub enum MudroomJob {
    Player { base: String, id: String, token: String, name: String },
    /// Fetch only the events the client knows (ids/slugs): the server's wall is private, not listable.
    Wall { base: String, refs: Vec<String> },
    Post { base: String, player: String, token: String, temp_id: String, body: Value },
    Attempt { base: String, player: String, token: String, event_id: String, body: Value },
    /// Toggle an own server event's cancelled mark (host only): POST /api/mudroom/events/:id/cancel.
    Cancel { base: String, player: String, token: String, event_id: String, cancelled: bool },
}

/// What came back, applied on the main thread.
#[derive(Debug, Clone)]
pub enum MudroomDone {
    Player { id: String, token: String, name: String },
    Wall(Vec<MudroomEvent>),
    Posted { temp_id: String, event: MudroomEvent },
    Attempt { event: MudroomEvent },
    Cancelled { event: MudroomEvent },
    Failed { what: &'static str, message: String },
}

pub struct MudroomSync {
    jobs: Sender<MudroomJob>,
    done: Receiver<MudroomDone>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(3)))
        .timeout_global(Some(Duration::from_secs(20)))
        .user_agent(format!("{}/{}", crate::product::NAME, crate::product::VERSION))
        .build()
        .into()
}

fn err_text(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(409) => "that name is already playing from another address".into(),
        ureq::Error::StatusCode(401) => "the server did not recognize this player here".into(),
        ureq::Error::StatusCode(code) => format!("server answered {code}"),
        _ => "can't reach the Mudroom server".into(),
    }
}

fn call_json(agent: &ureq::Agent, method: &str, url: &str, body: Option<&Value>, headers: &[(&str, String)]) -> Result<Value, String> {
    let mut resp = if method.eq_ignore_ascii_case("POST") {
        let mut req = agent.post(url);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req.header("Content-Type", "application/json")
            .send(body.cloned().unwrap_or(Value::Null).to_string())
            .map_err(err_text)?
    } else if method.eq_ignore_ascii_case("DELETE") {
        let mut req = agent.delete(url);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req.call().map_err(err_text)?
    } else {
        let mut req = agent.get(url);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req.call().map_err(err_text)?
    };
    let text = resp
        .body_mut()
        .with_config()
        .limit(32 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| format!("bad server answer: {e}"))
}

fn event_of(v: &Value) -> Result<MudroomEvent, String> {
    let ev = v.get("event").cloned().unwrap_or_else(|| v.clone());
    serde_json::from_value(ev).map_err(|e| format!("bad event from server: {e}"))
}

fn run_job(agent: &ureq::Agent, job: MudroomJob) -> MudroomDone {
    match job {
        MudroomJob::Player { base, id, token, name } => {
            let body = json!({ "id": id, "token": token, "name": name });
            match call_json(agent, "POST", &format!("{base}/api/mudroom/players"), Some(&body), &[]) {
                Ok(v) => match v.get("player") {
                    Some(p) => MudroomDone::Player {
                        id: p.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                        token: p.get("token").and_then(Value::as_str).unwrap_or("").to_string(),
                        name: p.get("name").and_then(Value::as_str).unwrap_or("").to_string(),
                    },
                    None => MudroomDone::Failed { what: "player", message: "server sent no player".into() },
                },
                Err(message) => MudroomDone::Failed { what: "player", message },
            }
        }
        MudroomJob::Wall { base, refs } => {
            let body = json!({ "refs": refs });
            match call_json(agent, "POST", &format!("{base}/api/mudroom/events/lookup"), Some(&body), &[]) {
                Ok(v) => {
                    let events: Result<Vec<MudroomEvent>, _> = v
                        .get("events")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(|e| serde_json::from_value(e.clone()).ok()).collect())
                        .ok_or(());
                    match events {
                        Ok(events) => MudroomDone::Wall(events),
                        Err(()) => MudroomDone::Failed { what: "wall", message: "server sent no events".into() },
                    }
                }
                Err(message) => MudroomDone::Failed { what: "wall", message },
            }
        }
        MudroomJob::Post { base, player, token, temp_id, body } => {
            let headers = [("x-mudroom-player", player), ("x-mudroom-token", token)];
            match call_json(agent, "POST", &format!("{base}/api/mudroom/events"), Some(&body), &headers) {
                Ok(v) => match event_of(&v) {
                    Ok(event) => MudroomDone::Posted { temp_id, event },
                    Err(message) => MudroomDone::Failed { what: "post", message },
                },
                Err(message) => MudroomDone::Failed { what: "post", message },
            }
        }
        MudroomJob::Attempt { base, player, token, event_id, body } => {
            let headers = [("x-mudroom-player", player), ("x-mudroom-token", token)];
            match call_json(agent, "POST", &format!("{base}/api/mudroom/events/{event_id}/attempts"), Some(&body), &headers) {
                Ok(v) => match event_of(&v) {
                    Ok(event) => MudroomDone::Attempt { event },
                    Err(message) => MudroomDone::Failed { what: "attempt", message },
                },
                Err(message) => MudroomDone::Failed { what: "attempt", message },
            }
        }
        MudroomJob::Cancel { base, player, token, event_id, cancelled } => {
            let headers = [("x-mudroom-player", player), ("x-mudroom-token", token)];
            let encoded: String = url::form_urlencoded::byte_serialize(event_id.as_bytes()).collect();
            let body = json!({ "cancelled": cancelled });
            match call_json(agent, "POST", &format!("{base}/api/mudroom/events/{encoded}/cancel"), Some(&body), &headers) {
                Ok(v) => match event_of(&v) {
                    Ok(event) => MudroomDone::Cancelled { event },
                    Err(message) => MudroomDone::Failed { what: "cancel", message },
                },
                Err(message) => MudroomDone::Failed { what: "cancel", message },
            }
        }
    }
}

impl MudroomSync {
    /// Starts the background thread (one, for the life of the app).
    pub fn start() -> MudroomSync {
        let (jobs, job_rx) = unbounded::<MudroomJob>();
        let (tx, done) = unbounded::<MudroomDone>();
        let _ = std::thread::Builder::new().name("omc-mudroom".into()).spawn(move || {
            let agent = agent();
            for job in job_rx {
                let _ = tx.send(run_job(&agent, job));
            }
        });
        MudroomSync { jobs, done }
    }

    pub fn send(&self, job: MudroomJob) {
        let _ = self.jobs.send(job);
    }

    pub fn try_recv(&self) -> Option<MudroomDone> {
        self.done.try_recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// Reads one HTTP request and answers with `body` as JSON.
    fn serve_one(listener: TcpListener, body: &'static str, seen: std::sync::mpsc::Sender<String>) {
        std::thread::spawn(move || {
            let (mut s, _) = listener.accept().expect("accept");
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            let mut want = None;
            loop {
                let n = s.read(&mut chunk).expect("read");
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if want.is_none() {
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..i]).to_string();
                        let len = head
                            .lines()
                            .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                            .unwrap_or(0);
                        want = Some((i + 4, len, head));
                    }
                }
                if let Some((start, len, _)) = &want {
                    if buf.len() >= start + len {
                        break;
                    }
                }
            }
            let (start, len, head) = want.expect("headers");
            seen.send(format!("{head}\n\n{}", String::from_utf8_lossy(&buf[start..start + len]))).unwrap();
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            s.write_all(resp.as_bytes()).unwrap();
        });
    }

    const EVENT: &str = r#"{"event":{"id":"e1","slug":"s","title":"POSTED","hostId":"me","hostName":"Sam","rules":{"slots":4,"attempts":1,"laps":1,"track":"THE EXCAVATION","ghost":"soft","condition":"CLEAR"},"photo":{"pos":0.6,"cam":0,"condition":"CLEAR"},"racers":[{"id":"me","name":"Sam","bestMs":99000,"wheelsLost":0,"shot":{"pos":0.6,"cam":0,"condition":"CLEAR"},"attempts":1,"attemptLog":[{"timeMs":99000,"wheelsLost":0,"abandoned":false,"atMs":1}],"mine":false}],"createdMs":1}}"#;
    const CANCELLED: &str = r#"{"ok":true,"event":{"id":"e1","slug":"s","title":"POSTED","hostId":"me","hostName":"Sam","rules":{"slots":4,"attempts":1,"laps":1,"track":"THE EXCAVATION","ghost":"soft","condition":"CLEAR"},"photo":{"pos":0.6,"cam":0,"condition":"CLEAR"},"racers":[{"id":"me","name":"Sam","bestMs":99000,"wheelsLost":0,"shot":{"pos":0.6,"cam":0,"condition":"CLEAR"},"attempts":1,"attemptLog":[{"timeMs":99000,"wheelsLost":0,"abandoned":false,"atMs":1}],"mine":false}],"createdMs":1,"cancelled":true}}"#;

    #[test]
    fn a_post_job_sends_the_poster_and_returns_the_posted_event() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        serve_one(listener, EVENT, tx);
        let sync = MudroomSync::start();
        let body = json!({
            "title": "POSTED", "timeMs": 99000, "rules": {"slots": 4},
            "posterImage": "data:image/png;base64,iVBORw0KGgo=",
        });
        sync.send(MudroomJob::Post {
            base: format!("http://127.0.0.1:{port}"), player: "me".into(), token: "tok".into(),
            temp_id: "local-1".into(), body,
        });
        let mut done = None;
        for _ in 0..200 {
            if let Some(d) = sync.try_recv() {
                done = Some(d);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let request = rx.recv_timeout(std::time::Duration::from_secs(2)).expect("server got the POST");
        match done.expect("post answer") {
            MudroomDone::Posted { temp_id, event } => {
                assert_eq!(temp_id, "local-1");
                assert_eq!(event.title, "POSTED");
                assert_eq!(event.best_ms(), 99_000);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(request.starts_with("POST /api/mudroom/events HTTP/1.1"), "{request}");
        assert!(request.to_ascii_lowercase().contains("x-mudroom-token: tok"), "{request}");
        assert!(request.contains("\"posterImage\":\"data:image/png;base64,iVBORw0KGgo=\""), "{request}");
    }

    #[test]
    fn a_cancel_job_deletes_nothing_and_returns_the_event_marked_cancelled() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        serve_one(listener, CANCELLED, tx);
        let sync = MudroomSync::start();
        sync.send(MudroomJob::Cancel {
            base: format!("http://127.0.0.1:{port}"), player: "me".into(), token: "tok".into(), event_id: "e1".into(), cancelled: true,
        });
        let mut done = None;
        for _ in 0..200 {
            if let Some(d) = sync.try_recv() {
                done = Some(d);
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        let request = rx.recv_timeout(std::time::Duration::from_secs(2)).expect("server got the cancel");
        match done.expect("cancel answer") {
            MudroomDone::Cancelled { event } => {
                assert_eq!(event.id, "e1");
                assert!(event.cancelled);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(request.starts_with("POST /api/mudroom/events/e1/cancel HTTP/1.1"), "{request}");
        assert!(request.to_ascii_lowercase().contains("x-mudroom-token: tok"), "{request}");
        assert!(request.contains("\"cancelled\":true"), "{request}");
    }
}
