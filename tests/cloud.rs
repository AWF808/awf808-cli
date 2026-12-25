//! The client against a small synthetic service. No account and no network.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    process::{Command, Output},
    sync::{Arc, Mutex},
};

const TOKEN: &str = "synthetic-session";
const PLACE: &str = "00000000-0000-7000-8000-000000000001";
const CORE: &str = "00000000-0000-7000-8000-000000000002";
const TEAM: &str = "00000000-0000-7000-8000-000000000003";
const SEAT: &str = "00000000-0000-7000-8000-000000000004";
const TASK: &str = "00000000-0000-7000-8000-000000000005";
const FILE: &str = "00000000-0000-7000-8000-000000000006";
/// SHA-256 of `17`.
const DIGEST: &str = "4523540f1504cd17100c4835e85b7eefd49911580f8efff0599a8f283be6b9e3";

#[derive(Default)]
struct Cloud {
    polls: usize,
    refuse: bool,
    ended: bool,
    /// Requests that changed something, with their identities.
    changes: Vec<(String, String, Value)>,
    digest: Option<&'static str>,
}

type Shared = Arc<Mutex<Cloud>>;

fn problem(status: StatusCode, detail: &str) -> Response {
    let body = json!({"reason": "synthetic", "detail": detail, "remedy": "Ask an admin"});
    (status, [("content-type", "application/problem+json")], body.to_string()).into_response()
}

fn known(cloud: &Shared, headers: &HeaderMap) -> bool {
    assert_eq!(headers["api-version"], "1.0");
    assert!(headers["user-agent"].to_str().unwrap().starts_with("awf/"));
    let token = format!("Bearer {TOKEN}");
    !cloud.lock().unwrap().ended && headers.get("authorization").is_some_and(|v| v.as_bytes() == token.as_bytes())
}

fn answer(path: &str) -> Option<Value> {
    let core = format!("/core/v1/workspaces/{CORE}");
    let task = format!("/core/v1/occurrences/{TASK}");
    Some(match path {
        "/v1/me" => json!({
            "user": {"id": PLACE, "display_name": "Ada", "email": "ada@example.test"}, "status": "active", "plan": "free",
            "memberships": [{"workspace_id": PLACE, "workspace_name": "Orders", "role": "admin", "status": "active"}]}),
        p if p == format!("/v1/workspaces/{PLACE}") => json!({"id": PLACE, "core_workspace_id": CORE}),
        p if p == format!("/v1/workspaces/{PLACE}/resources") => json!({
            "plan": "free", "host": "personal", "earlier_work_waits": false,
            "waits": {"reason": "node_unavailable", "detail": "None of your computers is connected"}}),
        p if p == format!("/v1/workspaces/{PLACE}/runs") => json!({"items": [
            {"node_name": "laptop", "host": "personal", "model": "m", "payer": "customer", "occurrence_id": TASK}]}),
        p if p == format!("{core}/teams") => json!({"items": [{"id": TEAM, "name": "Sales", "status": "active"}]}),
        p if p == format!("{core}/agents") => json!({"items": []}),
        p if p == format!("{core}/work") => json!({"items": [{"id": TASK, "title": "Add\u{1b}[2J", "state": "done"}]}),
        p if p == format!("/core/v1/teams/{TEAM}") => json!({"id": TEAM, "seats": [{"id": SEAT, "name": "Clerk"}]}),
        p if p == task => json!({
            "summary": {"id": TASK, "title": "Add", "state": "done", "revision": 4, "attempts": 1, "blockers": []},
            "outcome": {"summary": "The total is 17"}, "artifacts": [{"id": FILE, "name": "total.txt", "version": 1}],
            "verdicts": [{"effective": true, "results": [{"criterion": "total", "result": "met", "evidence": [FILE]}]}]}),
        p if p == format!("/core/v1/artifact-versions/{FILE}") => {
            json!({"id": FILE, "name": "../../total.txt", "digest": DIGEST})
        }
        _ => return None,
    })
}

async fn read(State(cloud): State<Shared>, Path(path): Path<String>, headers: HeaderMap) -> Response {
    if !known(&cloud, &headers) {
        return problem(StatusCode::UNAUTHORIZED, "Sign in");
    }
    let path = format!("/{path}");
    if path == format!("/core/v1/artifact-versions/{FILE}/content") {
        return cloud.lock().unwrap().digest.unwrap_or("17").into_response();
    }
    answer(&path).map_or_else(|| problem(StatusCode::NOT_FOUND, "Not found"), |v| Json(v).into_response())
}

async fn change(State(cloud): State<Shared>, Path(path): Path<String>, headers: HeaderMap, body: String) -> Response {
    let path = format!("/{path}");
    // The service refuses a body where the change has none, and the other way round.
    let json = headers.get("content-type").is_some_and(|t| t == "application/json");
    if (path == "/v1/auth/sign-out") != body.is_empty() || !(body.is_empty() || json) {
        return problem(StatusCode::BAD_REQUEST, "This operation takes no body, or needs one");
    }
    let body: Value = serde_json::from_str(&body).unwrap_or_default();
    match path.as_str() {
        "/v1/client-sign-ins" => {
            let started = json!({"code": "BCDF-GHJK", "poll_token": "synthetic-poll", "interval_seconds": 1});
            return Json(started).into_response();
        }
        "/v1/client-sign-ins/collect" => {
            assert_eq!(body["poll_token"], "synthetic-poll");
            let mut cloud = cloud.lock().unwrap();
            cloud.polls += 1;
            return Json(match (cloud.polls, cloud.refuse) {
                (1, _) => json!({"status": "pending"}),
                (_, true) => json!({"status": "refused"}),
                _ => json!({"status": "approved", "token": TOKEN, "expires_at": "2030-01-01T00:00:00Z",
                            "user": {"display_name": "Ada"}}),
            })
            .into_response();
        }
        _ => {}
    }
    if !known(&cloud, &headers) {
        return problem(StatusCode::UNAUTHORIZED, "Sign in");
    }
    let mut cloud = cloud.lock().unwrap();
    if path == "/v1/auth/sign-out" {
        cloud.ended = true;
        return StatusCode::NO_CONTENT.into_response();
    }
    if path.ends_with("/cancel") {
        return problem(StatusCode::FORBIDDEN, "You may not cancel work of this team");
    }
    let id = headers["awf-request-id"].to_str().unwrap().to_owned();
    cloud.changes.push((path, id, body));
    Json(json!({"data": {"id": TASK}})).into_response()
}

struct Terminal {
    cloud: Shared,
    server: String,
    home: PathBuf,
}

impl Terminal {
    async fn new() -> Terminal {
        let cloud = Shared::default();
        let routes = Router::new().route("/{*path}", get(read).merge(post(change))).with_state(cloud.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, routes).await });
        let home = std::env::temp_dir().join(format!("awf-cli-{}-{}", std::process::id(), server.rsplit(':').next().unwrap()));
        std::fs::create_dir_all(&home).unwrap();
        Terminal { cloud, server, home }
    }

    async fn run(&self, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_awf"));
        command.env_clear().env("AWF_CONFIG_HOME", self.home.join("config")).env("AWF_SERVER", &self.server);
        command.current_dir(&self.home).args(args);
        tokio::task::spawn_blocking(move || command.output().unwrap()).await.unwrap()
    }

    async fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args).await;
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    async fn fails(&self, args: &[&str]) -> String {
        let out = self.run(args).await;
        assert!(!out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stdout));
        String::from_utf8(out.stderr).unwrap()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.home);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_signs_in_works_and_signs_out() {
    use std::os::unix::fs::PermissionsExt;
    let it = Terminal::new().await;
    assert!(it.fails(&["tasks", "list"]).await.contains("awf login"));
    let shown = it.run(&["login", "--label", "Test"]).await;
    let text = String::from_utf8_lossy(&shown.stderr).into_owned();
    assert!(shown.status.success() && text.contains("BCDF-GHJK") && text.contains("/terminal"), "{text}");
    assert!(!text.contains(TOKEN) && !text.contains("synthetic-poll"), "a secret is never shown");
    let file = it.home.join("config/sessions.json");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);

    let status = it.ok(&["status"]).await;
    assert!(status.contains("Ada (ada@example.test)") && status.contains("Free"), "{status}");
    assert!(status.contains("None of your computers is connected"), "{status}");
    assert!(it.ok(&["workspaces"]).await.contains("* "));
    it.ok(&["workspaces", "use", "Orders"]).await;
    let list = it.ok(&["tasks", "list", "--state", "done"]).await;
    assert!(list.contains(TASK) && !list.contains('\u{1b}'), "{list:?}");
    let task = it.ok(&["tasks", "show", TASK]).await;
    assert!(task.contains("The total is 17") && task.contains(FILE), "{task}");
    assert!(it.ok(&["runs", TASK]).await.contains("customer"));
    let json: Value = serde_json::from_str(&it.ok(&["--json", "teams"]).await).unwrap();
    assert_eq!(json["items"][0]["name"], "Sales");

    // A published name never leaves the folder.
    it.ok(&["files", "download", FILE]).await;
    assert_eq!(std::fs::read(it.home.join("total.txt")).unwrap(), b"17");
    assert!(it.fails(&["files", "download", FILE]).await.contains("exists"));
    assert_eq!(it.ok(&["files", "download", FILE, "-o", "-"]).await, "17");
    it.cloud.lock().unwrap().digest = Some("18");
    assert!(it.fails(&["files", "download", FILE, "-o", "other"]).await.contains("digest"));
    assert!(!it.home.join("other").exists());

    let create = ["tasks", "create", "Add", "--team", "Sales", "--instructions", "4 and 7", "--criterion", "total=The total"];
    assert!(!it.ok(&[&create[..], &["--seat", "Clerk"]].concat()).await.contains("waits"));
    assert!(it.ok(&create).await.contains("waits until you assign it"), "nobody starts a task without a position");
    {
        let cloud = it.cloud.lock().unwrap();
        let (path, id, body) = &cloud.changes[0];
        assert_eq!(path, &format!("/core/v1/teams/{TEAM}/tasks"));
        assert!(id.len() == 36 && body["seat_id"] == SEAT && body["criteria"][0]["key"] == "total", "{body}");
    }
    // The service decides what a person may do.
    let refused = it.fails(&["tasks", "cancel", TASK, "--reason", "test"]).await;
    assert!(refused.contains("You may not cancel") && refused.contains("Ask an admin"), "{refused}");
    assert!(it.fails(&["-w", "Other", "teams"]).await.contains("no workspace Other"));
    assert!(it.fails(&["tasks", "show", "../../v1/me"]).await.contains("not an ID"));

    assert!(it.ok(&["logout"]).await.contains("Signed out"));
    assert!(!std::fs::read_to_string(&file).unwrap().contains(TOKEN));
    assert!(it.fails(&["status"]).await.contains("awf login"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_belongs_to_one_address_and_one_user() {
    let it = Terminal::new().await;
    it.ok(&["login"]).await;
    let other = Terminal::new().await;
    assert!(it.fails(&["--server", &other.server, "status"]).await.contains("awf login"));
    assert!(it.fails(&["--server", "http://app.awf808.com", "status"]).await.contains("https"));
    // An ended session asks for a new sign-in.
    it.cloud.lock().unwrap().ended = true;
    assert!(it.fails(&["status"]).await.contains("awf login"));
    // Another user of this computer could have read it.
    let file = it.home.join("config/sessions.json");
    std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    assert!(it.fails(&["status"]).await.contains("Other users can read"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_sign_in_leaves_nothing_behind() {
    let it = Terminal::new().await;
    it.cloud.lock().unwrap().refuse = true;
    assert!(it.fails(&["login"]).await.contains("refused"));
    assert!(!it.home.join("config/sessions.json").exists());
    assert_eq!(it.ok(&["logout"]).await, "You are not signed in\n");
}
