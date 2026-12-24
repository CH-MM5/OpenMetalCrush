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
    Wall { base: String },
    Post { base: String, player: String, token: String, temp_id: String, body: Value },
    Attempt { base: String, player: String, token: String, event_id: String, body: Value },
}

/// What came back, applied on the main thread.
#[derive(Debug, Clone)]
pub enum MudroomDone {
    Player { id: String, token: String, name: String },
    Wall(Vec<MudroomEvent>),
    Posted { temp_id: String, event: MudroomEvent },
    Attempt { event: MudroomEvent },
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
    let post = method.eq_ignore_ascii_case("POST");
    let mut resp = if post {
        let mut req = agent.post(url);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        req.header("Content-Type", "application/json")
            .send(body.cloned().unwrap_or(Value::Null).to_string())
            .map_err(err_text)?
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
        MudroomJob::Wall { base } => match call_json(agent, "GET", &format!("{base}/api/mudroom/events"), None, &[]) {
            Ok(v) => {
                let events: Result<Vec<MudroomEvent>, _> = v
                    .get("events")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|e| serde_json::from_value(e.clone()).ok()).collect())
                    .ok_or(());
                match events {
                    Ok(events) => MudroomDone::Wall(events),
                    Err(()) => MudroomDone::Failed { what: "wall", message: "server sent no wall".into() },
                }
            }
            Err(message) => MudroomDone::Failed { what: "wall", message },
        },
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
