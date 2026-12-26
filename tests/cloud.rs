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
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
};

const TOKEN: &str = "synthetic-session";
const OTHER: &str = "00000000-0000-7000-8000-000000000007";
const OTHER_CORE: &str = "00000000-0000-7000-8000-000000000008";
const PLACE: &str = "00000000-0000-7000-8000-000000000001";
const CORE: &str = "00000000-0000-7000-8000-000000000002";
const TEAM: &str = "00000000-0000-7000-8000-000000000003";
const SEAT: &str = "00000000-0000-7000-8000-000000000004";
const TASK: &str = "00000000-0000-7000-8000-000000000005";
const ATTEMPT: &str = "00000000-0000-7000-8000-000000000010";
const QUESTION: &str = "00000000-0000-7000-8000-000000000009";
const MANAGER: &str = "00000000-0000-7000-8000-000000000011";
const FILE: &str = "00000000-0000-7000-8000-000000000006";
/// SHA-256 of `17`.
const DIGEST: &str = "4523540f1504cd17100c4835e85b7eefd49911580f8efff0599a8f283be6b9e3";

#[derive(Default)]
struct Cloud {
    polls: usize,
    second_workspace: bool,
    decision_reads: usize,
    manager: bool,
    in_progress: bool,
    finish_after_read: bool,
    dashboard_answer: bool,
    expired_approval: bool,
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
        p if p == format!("/v1/workspaces/{PLACE}") => json!({"id": PLACE, "core_workspace_id": CORE,"account_id":SEAT}),
        p if p == format!("/v1/workspaces/{PLACE}/resources") => json!({
            "plan": "free", "host": "personal", "inference":"customer_account", "inference_payer":"customer", "earlier_work_waits": false,
            "waits": {"reason": "node_unavailable", "detail": "None of your computers is connected"}}),
        p if p == format!("/v1/workspaces/{PLACE}/runs") => json!({"items": [
            {"core_attempt_id": ATTEMPT,"node_name": "laptop", "host": "personal","inference":"customer_account","inference_payer":"customer", "model": "m", "payer": "customer", "occurrence_id": TASK}]}),
        p if p == format!("/v1/workspaces/{OTHER}") => json!({"id": OTHER, "core_workspace_id": OTHER_CORE}),
        p if p == format!("{core}/overview") => {
            json!({"running":[], "ready":[], "completed":[{"title":"Add","id":TASK}], "events":[{"kind":"task.done"}]})
        }
        p if p == format!("/core/v1/workspaces/{OTHER_CORE}/overview") => json!({"running":[], "ready":[], "completed":[], "events":[]}),
        p if p == format!("{core}/needs-input") => json!({"items":[{"id":QUESTION,"status":"open","question":"What next?"}]}),
        p if p == format!("{core}/teams") => json!({"items": [{"id": TEAM, "name": "Sales", "status": "active"}]}),
        p if p == format!("{core}/agents") => json!({"items": [{"name": "Checker", "harness": "github_copilot", "model": "review"}]}),
        p if p == format!("{core}/nodes") => json!({"items": [
            {"name": "laptop", "status": "active", "online": true, "capabilities": {
                "isolation": {"enforced": true}, "harnesses": [
                    {"harness": "claude_code", "ready": true, "models": [{"model": "test-a"}, {"model": "test-b"}]},
                    {"harness": "pi", "ready": false, "models": [{"model": "unavailable"}]}
                ]}},
            {"name": "offline", "status": "active", "online": false, "capabilities": {
                "isolation": {"enforced": true}, "harnesses": [{"harness": "cursor", "ready": true, "models": [{"model": "old"}]}]}}
        ]}),
        p if p == format!("{core}/work") => json!({"items": [{"id": TASK, "title": "Add\u{1b}[2J", "state": "done"}]}),
        p if p == format!("/core/v1/teams/{TEAM}") => {
            json!({"id": TEAM, "name":"Sales", "workspace_id": CORE, "goal":"Manage orders", "seats": [{"id": SEAT, "name": "Clerk"}]})
        }
        p if p == task => json!({
            "attempts":[{"id":ATTEMPT,"number":1,"agent_name":"Ada","model":"m","progress":{"note":"Writing the total"},"evidence":[FILE]}],
            "summary": {"id": TASK,"team_id": TEAM, "title": "Add", "state": "done", "revision": 4, "attempts": 1, "blockers": []},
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
    if cloud.lock().unwrap().manager {
        if path == format!("/v1/workspaces/{PLACE}/resources") {
            let mut ready = answer(&path).unwrap();
            ready["waits"] = Value::Null;
            return Json(ready).into_response();
        }
        if path == format!("/core/v1/teams/{TEAM}") {
            let mut team = answer(&path).unwrap();
            team["seats"].as_array_mut().unwrap().push(json!({"id":MANAGER,"name":"Planner","role":"manager",
                "assignment":{"agent_id":MANAGER,"agent_name":"Lead","permissions":["review"]}}));
            return Json(team).into_response();
        }
        if path == format!("/core/v1/occurrences/{TASK}") {
            return Json(json!({"summary":{"id":TASK,"team_id":TEAM,"state":"done","revision":2},
            "task":{"kind":"cli-delegation"},"outcome":{"data":{"tasks":[
                {"title":"Add","instructions":"Add orders","criterion":"Supply a total","position":"Clerk"},
                {"title":"Check","instructions":"Review the total","criterion":"Confirm accuracy","position":"Planner"}
            ]}}}))
            .into_response();
        }
    }
    if path == format!("/core/v1/artifact-versions/{FILE}/content") {
        return cloud.lock().unwrap().digest.unwrap_or("17").into_response();
    }
    if path == format!("/core/v1/occurrences/{TASK}") && cloud.lock().unwrap().in_progress {
        let mut state = cloud.lock().unwrap();
        if state.finish_after_read {
            state.in_progress = false;
        }
        let mut running = answer(&path).unwrap();
        running["summary"]["state"] = "in_progress".into();
        running["outcome"] = Value::Null;
        return Json(running).into_response();
    }
    if path == format!("/core/v1/decision-requests/{QUESTION}") {
        let mut state = cloud.lock().unwrap();
        state.decision_reads += 1;
        let mut decision = json!({"workspace_id":CORE,"id":QUESTION,"revision":3,"status":"open","can_answer":true,
            "team_name":"Sales","question":"What next?","options":[{"key":"file","label":"Use the file"}],"evidence":[FILE]});
        if state.expired_approval {
            decision["options"][0]["approves"] = true.into();
            decision["approval"] = json!({"current":false,"destination":"sample","material_version_id":FILE,"material_digest":DIGEST});
        }
        let changed = state.changes.last().map(|(path, _, _)| path.as_str()).unwrap_or_default();
        if state.dashboard_answer && state.decision_reads > 1 || changed.ends_with("/answer") {
            decision["status"] = "answered".into();
            decision["answer"] = json!({"choice":"file","delivered_at":"2026-12-26T00:00:00Z","delivered_to":{"name":"Clerk"}});
            decision["can_answer"] = false.into();
        } else if changed.ends_with("/defer") {
            decision["status"] = "deferred".into();
        }
        return Json(decision).into_response();
    }
    if path == format!("/core/v1/workspaces/{CORE}/work")
        && let Some((_, _, saved)) = cloud.lock().unwrap().changes.iter().find(|(path, _, _)| path.ends_with("/tasks"))
    {
        return Json(json!({"items":[{"id":TASK,"title":saved["title"],"state":"ready"}]})).into_response();
    }
    if path == "/v1/me" && cloud.lock().unwrap().second_workspace {
        let mut me = answer(&path).unwrap();
        me["memberships"].as_array_mut().unwrap().push(json!({"workspace_id":OTHER, "workspace_name":"Lab", "role":"reader", "status":"active"}));
        return Json(me).into_response();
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
    if path.contains("/occurrences/") && path.ends_with("/cancel") {
        return problem(StatusCode::FORBIDDEN, "You may not cancel work of this team");
    }
    let id = headers["awf-request-id"].to_str().unwrap().to_owned();
    if path == format!("/v1/accounts/{SEAT}/workspace-templates/portable") {
        assert_eq!(body, json!({"source_workspace_id":CORE,"preview_id":TASK}));
        cloud.changes.push((path, id, body));
        return Json(json!({"data":{"source_workspace_id":CORE,"portable_preview_id":TASK,"account_id":SEAT,"preview_id":"hosted",
            "digest":DIGEST,"name":"New workspace","account_name":"Personal","included":["One team"]}}))
        .into_response();
    }
    if path == format!("/v1/accounts/{SEAT}/workspace-templates") {
        assert_eq!(id, "confirm:hosted");
        assert_eq!(body, json!({"preview_id":"hosted"}));
        cloud.changes.push((path, id, body));
        return Json(json!({"data":{"account_id":SEAT,"id":TEAM,"name":"New workspace","status":"preparing"}})).into_response();
    }
    if let Some(action) = path.strip_prefix(&format!("/core/v1/workspaces/{CORE}/templates/")) {
        if body["target"] == "ambiguous" {
            return problem(StatusCode::CONFLICT, "Use an ID to distinguish these templates");
        }
        let mut result = json!({"workspace_id":CORE,"name":"Editor","kind":"Agent","yaml":"kind: Agent\n","conflicts":[],"missing_inputs":[]});
        match action {
            "preview" if body["catalog"] == "collection" => {
                result["preview_id"] = json!(TASK);
                result["kind"] = json!("Workspace");
                result["digest"] = json!(DIGEST);
            }
            "preview" => result["preview_id"] = json!("reviewed"),
            "import" => {
                assert_eq!(body, json!({"preview_id":"reviewed","confirm":true}));
                result["applied"] = json!(true);
                result["resource_id"] = json!(TEAM);
            }
            "test" | "evaluate" => {
                assert_eq!(body, json!({"target":"editor","confirm":true}));
                result["report"] = json!({"status":"passed","verified":false});
            }
            "validate" | "cancel" | "export" | "reports" => {}
            _ => panic!("unexpected action {action}"),
        }
        cloud.changes.push((path, id, body));
        return Json(json!({"data":result})).into_response();
    }
    if let Some((old_path, _, old)) = cloud.changes.iter().find(|(_, key, _)| key == &id) {
        if old_path != &path || old != &body {
            return problem(StatusCode::CONFLICT, "Changed request");
        }
        return Json(json!({"reference":{"replayed":true},"data":{"id":TASK}})).into_response();
    }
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
        self.input(args, "").await
    }

    async fn input(&self, args: &[&str], lines: &str) -> Output {
        use std::io::Write;
        let lines = lines.to_owned();
        let mut command = Command::new(env!("CARGO_BIN_EXE_awf"));
        command.env_clear().env("AWF_CONFIG_HOME", self.home.join("config")).env("AWF_SERVER", &self.server);
        command.current_dir(&self.home).args(args);
        tokio::task::spawn_blocking(move || {
            let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(lines.as_bytes()).unwrap();
            child.wait_with_output().unwrap()
        })
        .await
        .unwrap()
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
    let models = it.ok(&["nodes", "--models"]).await;
    assert!(models.contains("Claude Code") && models.contains("test-a") && models.contains("test-b"), "{models}");
    assert!(!models.contains("unavailable") && !models.contains("offline"), "{models}");
    let nodes: Value = serde_json::from_str(&it.ok(&["--json", "nodes", "--models"]).await).unwrap();
    assert_eq!(nodes["items"][1]["online"], false);
    assert!(it.ok(&["agents"]).await.contains("GitHub Copilot"));
    let agents: Value = serde_json::from_str(&it.ok(&["--json", "agents"]).await).unwrap();
    assert_eq!(agents["items"][0]["harness"], "github_copilot");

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

#[tokio::test(flavor = "multi_thread")]
async fn navigate_two_workspaces_without_a_worker_or_model() {
    let it = Terminal::new().await;
    it.cloud.lock().unwrap().second_workspace = true;
    assert!(it.fails(&[]).await.contains("Choose a command"));
    assert!(it.fails(&["--json", "interactive"]).await.contains("--json"));
    assert_eq!(it.cloud.lock().unwrap().polls, 0);
    let out = it.input(&["interactive"], "0\n1\n/help\nt\n1\n/workspaces\n2\nq\n").await;
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && err.contains("/terminal"), "{err}");
    let text = String::from_utf8(out.stdout).unwrap();
    for expected in ["Enter a number", "/teams", "Orders", "Add", "What next?", "task.done", "Manage orders", "Clerk", "Lab"] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
    assert!(!text.contains(TOKEN));
    let again = it.ok(&["interactive"]).await;
    assert!(again.contains("Lab") && !again.contains("Orders") && !again.contains("What next?"), "{again}");
    assert!(it.cloud.lock().unwrap().changes.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn preview_edit_submit_then_cancel_an_unassigned_draft() {
    let it = Terminal::new().await;
    let lines = concat!(
        "n\n1\n1\nAdd\nSum the orders\ninvalid\ntotal=17\n\ntitle\nCheck orders\ncreate\n",
        "/new\n1\n2\nDo not create\nMore orders\nnext=18\n\n\nq\n"
    );
    let out = it.input(&["interactive"], lines).await;
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let shown = String::from_utf8(out.stdout).unwrap();
    for expected in ["Clerk", "vacant", "personal", "your signed-in account", "Unassigned", "Draft discarded", TASK] {
        assert!(shown.contains(expected), "{expected} in {shown}");
    }
    let page: Value = serde_json::from_str(&it.ok(&["--json", "tasks", "list"]).await).unwrap();
    assert_eq!(page["items"][0]["id"], TASK);
    assert_eq!(page["items"][0]["title"], "Check orders");
    let cloud = it.cloud.lock().unwrap();
    assert_eq!(cloud.changes.len(), 1);
    let (path, _, body) = &cloud.changes[0];
    assert_eq!(path, &format!("/core/v1/teams/{TEAM}/tasks"));
    assert_eq!(body["title"], "Check orders");
    assert_eq!(body["criteria"][0]["text"], "17");
    assert_eq!(body["seat_id"], SEAT);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dashboard_answer_prevents_a_second_write() {
    let it = Terminal::new().await;
    it.cloud.lock().unwrap().dashboard_answer = true;
    let out = it.input(&["interactive"], "i\n1\nanswer\n1\nUse it\nsend\nq\n").await;
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success() && text.contains("Nothing sent") && text.contains("Delivered to Clerk") && text.contains(DIGEST), "{text}");
    assert!(it.cloud.lock().unwrap().changes.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn defer_or_send_one_revision_guarded_answer() {
    let it = Terminal::new().await;
    let out = it.input(&["interactive"], "/inbox\n1\ndefer\nChecking\ndefer\ni\n1\nanswer\n1\nUse it\nsend\nq\n").await;
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success() && text.contains("deferred") && text.contains("Delivered to Clerk"), "{text}");
    let cloud = it.cloud.lock().unwrap();
    assert_eq!(cloud.changes.len(), 2);
    assert!(cloud.changes[0].0.ends_with("/defer"));
    assert_eq!(cloud.changes[0].2, json!({"expected_revision":3,"reason":"Checking"}));
    assert!(cloud.changes[1].0.ends_with("/answer"));
    assert_eq!(cloud.changes[1].2, json!({"expected_revision":3,"choice":"file","text":"Use it"}));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outdated_approval_cannot_be_submitted() {
    let it = Terminal::new().await;
    it.cloud.lock().unwrap().expired_approval = true;
    let out = it.input(&["interactive"], "i\n1\nanswer\n1\napprove\nq\n").await;
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success() && text.contains("No approval sent") && text.contains("sample"), "{text}");
    assert!(it.cloud.lock().unwrap().changes.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnect_to_a_running_task_and_download_its_cited_version() {
    let it = Terminal::new().await;
    it.cloud.lock().unwrap().in_progress = true;
    let first = it.input(&["interactive"], "f\n1\n").await;
    let text = String::from_utf8(first.stdout).unwrap();
    assert!(first.status.success() && text.contains("in_progress") && text.contains("Writing the total"), "{text}");
    it.cloud.lock().unwrap().in_progress = false;
    let next = it.input(&["interactive"], &format!("/follow {TASK}\nd\n1\nresult.txt\n\nq\n")).await;
    let text = String::from_utf8(next.stdout).unwrap();
    assert!(next.status.success(), "{}", String::from_utf8_lossy(&next.stderr));
    for expected in ["The total is 17", "Attempt 1", "laptop", "customer_account", FILE] {
        assert!(text.contains(expected), "{expected} in {text}");
    }
    assert_eq!(std::fs::read(it.home.join("result.txt")).unwrap(), b"17");
    assert!(it.cloud.lock().unwrap().changes.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn live_follow_updates_without_more_input() {
    use std::{
        io::{BufRead, BufReader, Write},
        time::Duration,
    };
    let it = Terminal::new().await;
    it.ok(&["login"]).await;
    it.cloud.lock().unwrap().in_progress = true;
    it.cloud.lock().unwrap().finish_after_read = true;
    let mut child = Command::new(env!("CARGO_BIN_EXE_awf"))
        .env_clear()
        .env("AWF_CONFIG_HOME", it.home.join("config"))
        .env("AWF_SERVER", &it.server)
        .arg("interactive")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut keyboard = child.stdin.take().unwrap();
    writeln!(keyboard, "/follow {TASK}").unwrap();
    let screen = child.stdout.take().unwrap();
    let result = tokio::task::spawn_blocking(move || {
        let mut running = false;
        let mut reader = BufReader::new(screen);
        for line in (&mut reader).lines() {
            let line = line.unwrap();
            running |= line.contains("in_progress");
            if line.contains("The total is 17") {
                return (running, reader);
            }
        }
        (false, reader)
    });
    let observed = tokio::time::timeout(Duration::from_secs(12), result).await;
    // Disconnect even on timeout, so no background process can outlive the test.
    drop(keyboard);
    let status = tokio::task::spawn_blocking(move || child.wait().unwrap()).await.unwrap();
    assert!(status.success() && observed.unwrap().unwrap().0);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_proposals_one_edited_assignment_and_no_duplicate_on_replay() {
    let it = Terminal::new().await;
    it.cloud.lock().unwrap().manager = true;
    let out = it.input(&["interactive"], "/delegate\n1\n1\nAdd the orders and review the total\nplan\nq\n").await;
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains(&format!("/proposal {TASK}")), "{text}");
    {
        let cloud = it.cloud.lock().unwrap();
        assert_eq!(cloud.changes.len(), 1);
        let planning = &cloud.changes[0].2;
        assert_eq!(planning["seat_id"], MANAGER);
        assert!(planning["instructions"].as_str().unwrap().contains("Add the orders and review the total"));
    }
    let preview = it.input(&["interactive"], &format!("/proposal {TASK}\n\nq\n")).await;
    assert!(String::from_utf8(preview.stdout).unwrap().contains("Confirm accuracy"));
    assert_eq!(it.cloud.lock().unwrap().changes.len(), 1);
    for _ in 0..2 {
        let out = it.input(&["interactive"], &format!("/proposal {TASK}\n2\n1\nsubmit\nq\n")).await;
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(out.status.success() && text.contains("2. Check · Clerk") && text.contains("Task 2 ·"), "{text}");
        let cloud = it.cloud.lock().unwrap();
        assert_eq!(cloud.changes.len(), 3);
        for i in 1..=2 {
            let (_, identity, body) = &cloud.changes[i];
            assert_eq!(identity, &format!("cli-proposal:{TASK}:{i}"));
            assert_eq!(body["intent"], *identity);
            assert_eq!(body["seat_id"], SEAT);
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_model_does_not_block_manual_work() {
    let it = Terminal::new().await;
    let out = it.input(&["interactive"], "/delegate\n/new\n1\n1\nAdd\nAdd orders\ntotal=17\n\ncreate\nq\n").await;
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(out.status.success() && text.contains("Manager unavailable") && text.contains("Created"), "{text}");
    let cloud = it.cloud.lock().unwrap();
    assert_eq!(cloud.changes.len(), 1);
    assert_eq!(cloud.changes[0].2["title"], "Add");
}

#[tokio::test(flavor = "multi_thread")]
async fn templates_require_explicit_review_and_separate_test_consent() {
    let it = Terminal::new().await;
    it.ok(&["login"]).await;
    let yaml = it.home.join("editor.yaml");
    std::fs::write(&yaml, "kind: Agent\n").unwrap();
    it.ok(&["template", "validate", "editor.yaml"]).await;
    let preview: Value =
        serde_json::from_str(&it.ok(&["template", "preview", "editor.yaml", "--name", "Proofreader", "--input", "region=west", "--json"]).await)
            .unwrap();
    assert_eq!(preview["preview_id"], "reviewed");
    assert!(it.fails(&["template", "import", "editor.yaml"]).await.contains("preview"));
    assert!(it.fails(&["template", "import", "--confirm", "reviewed", "--name", "Edited"]).await.contains("cannot be used"));
    std::fs::write(&yaml, "edited after preview").unwrap();
    assert!(it.ok(&["template", "import", "--confirm", "reviewed"]).await.contains(TEAM));
    for action in ["test", "evaluate"] {
        let denied: Value = serde_json::from_str(&it.fails(&["template", action, "editor", "--json"]).await).unwrap();
        assert!(denied["detail"].as_str().unwrap().contains("confirm-fixtures"));
        assert!(it.ok(&["template", action, "editor", "--confirm-fixtures"]).await.contains("passed"));
    }
    {
        let cloud = it.cloud.lock().unwrap();
        assert_eq!(cloud.changes.len(), 5);
        assert_eq!(cloud.changes[1].2, json!({"yaml":"kind: Agent\n","name":"Proofreader","inputs":{"region":"west"}}));
        assert_ne!(cloud.changes[1].1, cloud.changes[2].1);
    }
    it.ok(&["template", "reports", "editor"]).await;
    it.ok(&["template", "cancel", "other"]).await;
    let denied: Value = serde_json::from_str(&it.fails(&["template", "export", "ambiguous", "--json"]).await).unwrap();
    assert_eq!(denied["reason"], "synthetic");
    it.ok(&["template", "export", "editor", "--output", "copy.yaml"]).await;
    assert_eq!(std::fs::read_to_string(it.home.join("copy.yaml")).unwrap(), "kind: Agent\n");
    assert!(it.fails(&["template", "export", "editor", "--output", "copy.yaml"]).await.contains("Choose a new"));
}

#[tokio::test(flavor = "multi_thread")]
async fn workspace_previews_and_retries_use_the_owning_account() {
    let it = Terminal::new().await;
    it.ok(&["login"]).await;
    let plan: Value = serde_json::from_str(&it.ok(&["template", "preview", "collection", "--json"]).await).unwrap();
    assert_eq!(plan["account_name"], "Personal");
    let token = plan["preview_id"].as_str().unwrap();
    let other = token.replace(CORE, TEAM);
    assert!(it.fails(&["template", "import", "--confirm", &other]).await.contains("where this preview was made"));
    for _ in 0..2 {
        let applied: Value = serde_json::from_str(&it.ok(&["template", "import", "--confirm", token, "--json"]).await).unwrap();
        assert_eq!(applied["workspace_id"], TEAM);
        assert_eq!(applied["provisioning"]["status"], "preparing");
    }
    let cloud = it.cloud.lock().unwrap();
    assert_eq!(cloud.changes.len(), 4);
    assert_eq!(cloud.changes[2], cloud.changes[3]);
    assert!(cloud.changes.iter().all(|(path, _, _)| !path.ends_with("/templates/import")));
}
