//! The private side as the person who runs it meets it: every test goes
//! through the router, with a small stand-in for the program.

#![allow(clippy::unwrap_used)]

use axum::{
    Json, Router,
    body::{Body, Bytes, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, Uri, header},
    response::{Html, IntoResponse, Response},
};
use serde_json::{Value, json};
use silene_formats::mapping::{Mapping, Target};
use silene_model::{Domain, Point, Record, SourceRecord, Visibility};
use silene_policy::{Context, Field, Policy};
use silene_server::{
    AppState, Language, Settings,
    admin::{
        self, About, AdminState, Authority, DomainReport, Extras, Finding, News, Online,
        OnlineState, Program, Reach, Said,
    },
    public_router,
};
use silene_sources::{
    config::{Connection, Kind, Source},
    schedule::Schedule,
};
use silene_store::{Mode, Store};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicI64, Ordering},
        mpsc::{Sender, channel},
    },
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tower::ServiceExt;

/// A desktop, or a server, where nothing happens.
#[derive(Default)]
struct Desk {
    server: bool,
    folders: Vec<PathBuf>,
    online: Mutex<Online>,
    replaced: Mutex<Option<i64>>,
    free: Arc<Mutex<Option<u64>>>,
}

impl Program for Desk {
    fn about(&self) -> About {
        About {
            desktop: !self.server,
            folders: self.folders.clone(),
            public_url: "http://127.0.0.1:7453".to_owned(),
            ..About::default()
        }
    }
    fn set_language(&self, _: Language) -> Said<()> {
        Ok(())
    }
    fn set_reach(&self, _: Reach) -> Said<()> {
        Ok(())
    }
    fn set_at_login(&self, _: bool) -> Said<()> {
        Ok(())
    }
    fn news(&self) -> News {
        News::default()
    }
    fn look_for_update(&self) {}
    fn install_update(&self) {}
    fn undo_update(&self) {}
    fn set_update_daily(&self, _: bool) -> Said<()> {
        Ok(())
    }
    fn backup(&self, _: Extras) -> Said<(String, File)> {
        Err("no backup here".to_owned())
    }
    fn restore(&self, _: &Path) -> Said<()> {
        Ok(())
    }
    fn import(&self, _: &Path) -> Said<()> {
        Ok(())
    }
    fn replaced_until(&self) -> Option<i64> {
        *self.replaced.lock().unwrap()
    }
    fn forget_replaced(&self) -> Said<()> {
        *self.replaced.lock().unwrap() = None;
        Ok(())
    }
    fn online(&self) -> Online {
        let mut online = self.online.lock().unwrap();
        let now = online.clone();
        if now.state == OnlineState::Asking {
            online.state = OnlineState::On;
        }
        now
    }
    fn check_domain(&self, domain: &str) -> Said<DomainReport> {
        let elsewhere = Finding {
            code: "name_elsewhere".to_owned(),
            blocks: true,
            text: "It leads elsewhere.".to_owned(),
            remedy: "Have it lead here.".to_owned(),
        };
        let findings = (domain != "catalogue.example.org").then_some(elsewhere);
        Ok(DomainReport {
            domain: domain.to_owned(),
            findings: findings.into_iter().collect(),
            ..DomainReport::default()
        })
    }
    fn authority(&self) -> Said<Authority> {
        Ok(Authority {
            name: "Proof & Co".to_owned(),
            terms: Some("https://proof.example/terms".to_owned()),
        })
    }
    fn obtain(&self, domain: &str, _: Option<&str>, agreed: bool) -> Said<()> {
        assert!(agreed);
        *self.online.lock().unwrap() = Online {
            state: OnlineState::Asking,
            domain: Some(domain.to_owned()),
            ..Online::default()
        };
        Ok(())
    }
    fn use_certificate(&self, _: &str, _: &[u8], _: &[u8]) -> Said<()> {
        Ok(())
    }
    fn go_offline(&self) -> Said<()> {
        *self.online.lock().unwrap() = Online::default();
        Ok(())
    }
    fn way_in(&self) -> Said<String> {
        Ok("http://127.0.0.1:7453/enter?code=1".to_owned())
    }
    fn access_request(&self, _: &str) -> String {
        "Dear colleagues".to_owned()
    }
    fn quit(&self) {}
    fn erase(&self) {}
    fn log(&self) -> String {
        String::new()
    }
    fn free_space(&self) -> Option<u64> {
        *self.free.lock().unwrap()
    }
}

struct Desktop {
    data: TempDir,
    public: Router,
    private: Router,
    admin: AdminState,
    /// How far ahead its clock is, in seconds.
    ahead: Arc<AtomicI64>,
}

struct Reply {
    status: StatusCode,
    to: String,
    text: String,
}

async fn ask(router: &Router, request: Request<Body>) -> Reply {
    let answer = router.clone().oneshot(request).await.unwrap();
    let status = answer.status();
    let to = answer.headers().get(header::LOCATION);
    let to = to.map_or("", |v| v.to_str().unwrap()).to_owned();
    let bytes = to_bytes(answer.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes).into_owned();
    Reply { status, to, text }
}

fn asking(address: &str) -> Request<Body> {
    Request::get(address)
        .header(header::HOST, "localhost")
        .header(header::ACCEPT_LANGUAGE, "en")
        .body(Body::empty())
        .unwrap()
}

fn sending(address: &str, body: &str) -> Request<Body> {
    Request::post(address)
        .header(header::ACCEPT_LANGUAGE, "en")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

impl Desktop {
    fn open(data: TempDir) -> Self {
        Self::with(data, Desk::default())
    }

    fn with(data: TempDir, desk: Desk) -> Self {
        Self::at(Arc::default(), data, desk)
    }

    fn at(ahead: Arc<AtomicI64>, data: TempDir, desk: Desk) -> Self {
        let (real, more) = (silene_store::system_clock(), ahead.clone());
        let clock = Arc::new(move || real() + more.load(Ordering::Relaxed));
        let store = Store::open_with_clock(data.path().join("silene.sqlite"), clock).unwrap();
        let state = AppState::new(store, Settings::default()).unwrap();
        let admin = AdminState::new(state.clone(), Arc::new(desk), data.path()).unwrap();
        admin.start().unwrap();
        Self {
            data,
            public: public_router(state),
            private: admin::router(admin.clone()),
            admin,
            ahead,
        }
    }

    fn wait(&self, hours: i64) {
        self.ahead.fetch_add(hours * 3600, Ordering::Relaxed);
    }

    fn new() -> Self {
        Self::open(tempfile::tempdir().unwrap())
    }

    /// Stops, and starts again on the same data.
    fn again(self) -> Self {
        self.again_on(Desk::default())
    }

    fn again_on(self, desk: Desk) -> Self {
        let Self {
            data,
            public,
            private,
            admin,
            ahead,
        } = self;
        drop((public, private));
        let_go(admin, &data);
        Self::at(ahead, data, desk)
    }

    /// A page, once whatever Silene does behind it has ended.
    async fn page(&self, address: &str) -> (String, String) {
        let mut at = address.to_owned();
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_secs(60) {
            let reply = ask(&self.private, asking(&at)).await;
            if reply.status == StatusCode::SEE_OTHER {
                at = reply.to;
            } else if reply.text.contains("data-refresh") {
                tokio::time::sleep(Duration::from_millis(50)).await;
            } else {
                assert_eq!(reply.status, StatusCode::OK, "{at}: {}", reply.text);
                return (at, reply.text);
            }
        }
        panic!("{at} never ends");
    }

    async fn proof(&self) -> String {
        let text = ask(&self.private, asking("/admin/language")).await.text;
        let rest = text.split("name=\"proof\" value=\"").nth(1).unwrap();
        rest.split('"').next().unwrap().to_owned()
    }

    /// Sends a form, and gives the page it leads to.
    async fn send(&self, address: &str, body: &str) -> (String, String) {
        let shown = self.shown(address).await;
        let body = format!("proof={}&{shown}&{body}", self.proof().await);
        let reply = ask(&self.private, sending(address, &body)).await;
        assert_eq!(
            reply.status,
            StatusCode::SEE_OTHER,
            "{address}: {}",
            reply.text
        );
        self.page(&reply.to).await
    }

    /// What the page of a form says it shows, for the buttons that agree to it.
    async fn shown(&self, address: &str) -> String {
        let source = address
            .strip_prefix("/admin/s/")
            .and_then(|a| a.rsplit_once('/'));
        let at = match source {
            Some((key, "publish")) => format!("/admin/s/{key}/preview"),
            Some((_, "accept")) => "/admin".to_owned(),
            None if address == "/admin/expert/access" => address.to_owned(),
            _ => return String::new(),
        };
        let (_, page) = self.page(&at).await;
        if page.contains(&format!("action=\"{address}\"")) {
            carried(&page, address)
        } else {
            String::new()
        }
    }

    /// Presses the button of a page that was opened some time ago.
    async fn press(&self, page: &str, action: &str, more: &str) -> (String, String) {
        let body = format!("{}&{more}", carried(page, action));
        let reply = ask(&self.private, sending(action, &body)).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.text);
        self.page(&reply.to).await
    }

    async fn upload(&self, address: &str, name: &str, content: &str) -> (String, String) {
        self.upload_with(address, "", name, content).await
    }

    /// The person wanted to change what is published.
    async fn upload_to_change(&self, address: &str, content: &str) -> (String, String) {
        let change = "--cut\r\nContent-Disposition: form-data; name=\"change\"\r\n\r\n1\r\n";
        self.upload_with(address, change, "new.csv", content).await
    }

    async fn upload_with(
        &self,
        address: &str,
        fields: &str,
        name: &str,
        content: &str,
    ) -> (String, String) {
        let proof = self.proof().await;
        let body = format!(
            "--cut\r\nContent-Disposition: form-data; name=\"proof\"\r\n\r\n{proof}\r\n{fields}\
             --cut\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\r\n\
             {content}\r\n--cut--\r\n"
        );
        let request = Request::post(address)
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=cut")
            .body(Body::from(body))
            .unwrap();
        let reply = ask(&self.private, request).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.text);
        self.page(&reply.to).await
    }

    /// Gives the address of a catalogue: the draft, and the page it leads to.
    async fn connect(&self, address: &str) -> (String, String) {
        let proof = self.proof().await;
        let body = format!(
            "--cut\r\nContent-Disposition: form-data; name=\"proof\"\r\n\r\n{proof}\r\n\
             --cut\r\nContent-Disposition: form-data; name=\"typed\"\r\n\r\n{address}\r\n--cut--\r\n"
        );
        let request = Request::post("/admin/new")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=cut")
            .body(Body::from(body))
            .unwrap();
        let draft = ask(&self.private, request).await.to;
        let (_, page) = self.page(&draft).await;
        (draft, page)
    }

    /// Pastes a configuration, and says yes to the place it names.
    async fn import(&self, body: &str) -> String {
        let body = format!("proof={}&{body}", self.proof().await);
        let place = "/admin/expert/configuration";
        let reply = ask(&self.private, sending(place, &body)).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
        let draft = "/admin/s/objects";
        let (_, page) = self.page(draft).await;
        if page.contains("The configuration asks") {
            self.send(&format!("{draft}/internal"), "").await;
        }
        reply.text
    }

    async fn public(&self, address: &str) -> Reply {
        ask(&self.public, asking(address)).await
    }

    async fn total(&self) -> u64 {
        let reply = self.public("/v1/search").await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
        let found: serde_json::Value = serde_json::from_str(&reply.text).unwrap();
        found["total"].as_u64().unwrap()
    }

    /// The museum's table, up to the button that publishes.
    async fn prepare(&self, rows: usize) -> String {
        self.send("/admin/language", "language=en").await;
        self.upload("/admin/new", "objects.csv", &table(rows)).await;
        self.send("/admin/s/objects/trade", "trade=museum").await;
        let (at, page) = self.send("/admin/s/objects/columns", COLUMNS).await;
        assert_eq!(at, "/admin/s/objects/fields", "{page}");
        self.send("/admin/s/objects/fields", FIELDS).await;
        let (at, page) = self
            .send("/admin/s/objects/reach", "site=Museum&reach=computer")
            .await;
        assert_eq!(at, "/admin/s/objects/preview", "{page}");
        page
    }

    async fn publish(&self, rows: usize) {
        self.prepare(rows).await;
        let (at, page) = self.send("/admin/s/objects/publish", "").await;
        assert_eq!(at, "/admin/s/objects/done", "{page}");
    }
}

/// What a browser sends of a form besides what the person fills in.
fn carried(page: &str, action: &str) -> String {
    let form = page.split(&format!("action=\"{action}\"")).nth(1);
    let form = form.unwrap_or_else(|| panic!("{action}: {page}"));
    let form = form.split("</form>").next().unwrap();
    let hidden = form.split("type=\"hidden\" name=\"").skip(1);
    let hidden = hidden.map(|input| {
        let mut parts = input.split('"');
        format!("{}={}", parts.next().unwrap(), parts.nth(1).unwrap())
    });
    hidden.collect::<Vec<_>>().join("&")
}

const COLUMNS: &str = "column:Inventory+number=inventory&column:Title=title\
    &column:Artist=creator&column:Description=description&column:Material=material&column:Insurance+value=insurance\
    &column:Public=ignore&who:Public=yes&public_value:Public=yes";
const FIELDS: &str =
    "field=titles&field=identifiers&field=makers&field=descriptions&field=materials";

/// One row in ten is not public.
fn table(rows: usize) -> String {
    let mut out =
        "Inventory number;Title;Artist;Description;Material;Insurance value;Public\n".to_owned();
    for n in 1..=rows {
        let public = if n % 10 == 0 { "no" } else { "yes" };
        out.push_str(&format!(
            "1990.{n};Teapot {n};Ada Fairlie;In good condition;earthenware;CANARY-{n};{public}\n"
        ));
    }
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn answers_survive_and_nothing_is_public_before_the_button() {
    let desk = Desktop::new();
    let page = desk.prepare(20).await;
    assert!(page.contains("Teapot"), "{page}");
    assert!(!page.contains("CANARY"), "{page}");
    let closed = desk.public("/v1/search").await;
    assert_eq!(closed.status, StatusCode::SERVICE_UNAVAILABLE);

    // The computer was switched off.
    let desk = desk.again();
    let (at, page) = desk.page("/admin").await;
    assert_eq!(at, "/admin/s/objects/preview", "{page}");
    let (at, _) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/done");
    assert_eq!(desk.total().await, 18);
    for address in ["/", "/v1/search?include=record", "/v1/search?q=CANARY"] {
        let text = desk.public(address).await.text;
        assert!(!text.contains("CANARY-"), "{address}: {text}");
    }
    let desk = desk.again();
    assert_eq!(desk.total().await, 18, "published again when it starts");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_menu_is_there_before_any_catalogue_and_after_a_failure() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    let menu = "href=\"/admin/maintenance\"";
    let (_, page) = desk.page("/admin/new").await;
    assert!(page.contains(menu), "{page}");
    assert!(page.contains("/admin/maintenance#restore"), "{page}");
    let (_, page) = desk.page("/admin/maintenance").await;
    assert!(page.contains("id=\"restore\" open"), "{page}");
    let (_, page) = desk.upload("/admin/new", "nothing.xml", "<").await;
    assert!(page.contains("could not"), "{page}");
    assert!(page.contains(menu), "{page}");
    let (_, page) = desk.send("/admin/expert", "on=1").await;
    assert!(page.contains("/admin/expert/log"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_draft_changes_nothing_and_what_it_withdraws_goes_at_once() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let records = "/v1/search?include=record&page_size=100";
    let before = desk.public(records).await.text;
    assert!(before.contains("Fairlie"));

    desk.send("/admin/s/objects/change", "").await;
    let (at, page) = desk
        .send("/admin/s/objects/fields", "field=titles&field=identifiers")
        .await;
    assert_eq!(at, "/admin/s/objects/preview");
    assert!(page.contains("No longer published"), "{page}");
    assert_eq!(desk.public(records).await.text, before);

    // The file is gone: what is stored has to be filtered without it.
    std::fs::remove_file(desk.data.path().join("uploads/objects/objects.csv")).unwrap();
    let body = carried(&page, "/admin/s/objects/publish");
    let applied = sending("/admin/s/objects/publish", &body);
    ask(&desk.private, applied).await;
    let after = desk.public(records).await.text;
    assert!(!after.contains("Fairlie"), "{after}");
    desk.page("/admin").await;
    let after = desk.public(records).await.text;
    assert!(!after.contains("Fairlie"), "{after}");
    assert_eq!(desk.total().await, 18);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_goes_online_once_the_name_leads_there_and_the_terms_are_accepted() {
    let desk = Desk {
        server: true,
        ..Desk::default()
    };
    let desk = Desktop::with(tempfile::tempdir().unwrap(), desk);
    desk.send("/admin/language", "language=en").await;
    let (here, ask_for) = ("/admin/online", "/admin/online/obtain");
    let look = "/admin/online/check";
    let (at, page) = desk.send(look, "domain=wrong.example.org").await;
    assert_eq!(at, here);
    for text in ["leads elsewhere", "Have it lead here", "Dear colleagues"] {
        assert!(page.contains(text), "{text}: {page}");
    }
    let proof = desk.proof().await;
    let refused = |body: &str| {
        let request = sending(ask_for, &format!("proof={proof}&{body}"));
        async { ask(&desk.private, request).await.status }
    };
    assert_eq!(refused("agreed=1").await, StatusCode::NOT_FOUND);

    let (_, page) = desk.send(look, "domain=catalogue.example.org").await;
    assert!(page.contains("proof.example"), "{page}");
    assert_eq!(refused("").await, StatusCode::BAD_REQUEST);
    let secret = "domain=x&chain=CHAIN&key=CANARY-KEY";
    let (_, page) = desk.send("/admin/online/certificate", secret).await;
    assert!(!page.contains("CANARY-KEY"));
    let (at, page) = desk.send(ask_for, "agreed=1").await;
    assert_eq!(at, here);
    assert!(page.contains("Your address is online"), "{page}");
    let body = format!("proof={proof}");
    let said = ask(&desk.private, sending("/admin/online/off", &body)).await;
    assert!(said.text.contains("no longer online"), "{}", said.text);
    let (_, page) = desk.page(here).await;
    assert!(page.contains("The address you want"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_personal_computer_makes_the_file_that_moves_the_catalogue() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let (_, page) = desk.page("/admin/online").await;
    assert!(
        page.contains("Museum would like to put its catalogue"),
        "{page}"
    );
    let body = format!("proof={}&domain=catalogue.example.org", desk.proof().await);
    let refused = ask(&desk.private, sending("/admin/online/check", &body)).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND);

    // Its folder has another name on the other computer.
    let Desktop {
        data,
        admin,
        public,
        private,
        ..
    } = desk;
    drop((public, private));
    let_go(admin, &data);
    let other = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(data.path()).unwrap() {
        let entry = entry.unwrap();
        std::fs::rename(entry.path(), other.path().join(entry.file_name())).unwrap();
    }
    let desk = Desktop::open(other);
    let (_, page) = desk.send("/admin/s/objects/read", "").await;
    assert!(!page.contains("role=\"alert\""), "{page}");
    assert_eq!(desk.total().await, 18);
}

/// The address a button of the page sends to, and what it says.
fn button(page: &str, says: &str) -> (String, String) {
    let at = page.find(says).unwrap_or_else(|| panic!("{says}: {page}"));
    let before = &page[..at];
    let last = |mark: &str| {
        let rest = before.rsplit(mark).next().unwrap();
        rest.split('"').next().unwrap().replace("&#x2f;", "/")
    };
    (last("action=\""), last("name=\"say\" value=\""))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_link_is_proposed_decided_published_and_undone() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let (_, page) = desk.page("/admin/links").await;
    assert!(page.contains("0 linked out of 1"), "{page}");
    let list = "/admin/links/material?with=aat";
    let (_, page) = desk.page(list).await;
    assert!(page.contains("a sure proposal"), "{page}");
    let (address, iri) = button(&page, "aria-label=\"Link");
    assert!(!address.contains("earthenware"), "a value in an address");
    let search = "/v1/search?include=record";
    assert!(!desk.public(search).await.text.contains(&iri));

    let said = format!("with=aat&list=1&say={iri}");
    let (at, page) = desk.send(&address, &said).await;
    assert_eq!(at, list);
    assert!(page.contains("/admin/links/publish"), "{page}");
    assert!(!desk.public(search).await.text.contains(&iri), "not yet");
    desk.send("/admin/links/publish", "").await;
    assert!(desk.public(search).await.text.contains(&iri));
    assert_eq!(desk.total().await, 18);

    // A new reading keeps the decision; undone, the link goes.
    desk.upload("/admin/s/objects/replace", "new.csv", &table(20))
        .await;
    assert!(desk.public(search).await.text.contains(&iri));
    let (_, page) = desk.page(&format!("{list}&show=accepted")).await;
    let (address, _) = button(&page, "aria-label=\"Undo");
    desk.send(&address, "with=aat&say=undo&show=accepted").await;
    desk.send("/admin/links/publish", "").await;
    assert!(!desk.public(search).await.text.contains(&iri));
}

#[tokio::test(flavor = "multi_thread")]
async fn no_name_leaves_before_the_person_has_seen_it_and_agreed() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let (_, page) = desk.page("/admin/links/agent?with=viaf").await;
    assert!(page.contains("not looked for yet"), "{page}");
    assert!(page.contains("Look at viaf.org too"), "{page}");
    let term = page.split("/admin/links/agent/").skip(1);
    let term = term
        .map(|t| t.split('?').next().unwrap())
        .find(|t| t.len() == 24);
    let address = format!("/admin/links/agent/{}", term.unwrap());
    let (_, page) = desk.page(&format!("{address}?with=viaf")).await;
    assert!(page.contains("Ada Fairlie</p>"), "the words sent: {page}");
    assert!(page.contains("viaf.org"));
    let body = format!("proof={}&with=viaf", desk.proof().await);
    let refused = ask(&desk.private, sending(&format!("{address}/ask"), &body)).await;
    assert!(!refused.status.is_success() && !refused.status.is_redirection());
}

/// Only its owner can read it: by its rights, or by those of the person's own
/// folder on Windows.
fn is_private(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o077 == 0
    }
    #[cfg(windows)]
    {
        let path = path.to_str().unwrap().replace('\'', "''");
        let told = std::process::Command::new("powershell")
            // That of a newer PowerShell above us hides the module we need.
            .env_remove("PSModulePath")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Acl -LiteralPath '{path}').Sddl"),
            ])
            .output()
            .unwrap();
        let failed = String::from_utf8_lossy(&told.stderr).into_owned();
        let told = String::from_utf8(told.stdout).unwrap();
        assert!(told.contains("D:"), "{told}{failed}");
        // Everyone, the users of this computer, whoever signed in.
        !["WD)", "BU)", "AU)"].iter().any(|who| told.contains(who))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_sent_is_for_its_owner_and_goes_with_its_source() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let uploads = desk.data.path().join("uploads");
    let sent = uploads.join("objects/objects.csv");
    assert!(is_private(&sent));
    desk.upload("/admin/s/objects/replace", "new.csv", &table(30))
        .await;
    assert!(is_private(&sent));
    assert_eq!(std::fs::read_to_string(&sent).unwrap(), table(30));
    assert_eq!(
        std::fs::read_dir(uploads.join("objects")).unwrap().count(),
        1
    );

    // What a stopped program was receiving, and a source long gone.
    std::fs::write(uploads.join("incoming-0.part"), "CANARY").unwrap();
    std::fs::create_dir(uploads.join("gone")).unwrap();
    std::fs::write(uploads.join("gone/old.csv"), "CANARY").unwrap();
    let desk = desk.again();
    let left = std::fs::read_dir(&uploads).unwrap();
    let left: Vec<_> = left.map(|e| e.unwrap().file_name()).collect();
    assert_eq!(left, ["objects"]);
    desk.send("/admin/s/objects/remove", "").await;
    assert_eq!(std::fs::read_dir(&uploads).unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_catalogue_without_its_file_stays_published_and_asks_for_it_when_it_changes() {
    let desk = Desktop::new();
    desk.publish(20).await;
    std::fs::remove_dir_all(desk.data.path().join("uploads")).unwrap();
    let desk = desk.again();
    let (_, page) = desk.page("/admin").await;
    assert!(page.contains("The catalogue stays published"), "{page}");
    let (_, page) = desk.send("/admin/s/objects/read", "").await;
    assert!(!page.contains("role=\"alert\""), "{page}");
    assert_eq!(desk.total().await, 18);
    let (_, page) = desk.page("/admin/maintenance").await;
    assert!(!page.contains("name=\"files\""), "there is none: {page}");

    let (at, page) = desk.send("/admin/s/objects/change", "").await;
    assert_eq!(at, "/admin/s/objects/replace?change=1");
    assert!(page.contains("name=\"change\"") && page.contains("Send your file again"));
    let (at, page) = desk
        .upload_to_change("/admin/s/objects/replace", &table(20))
        .await;
    assert_eq!(at, "/admin/s/objects/review", "{page}");
    assert_eq!(desk.total().await, 18);
    let (_, page) = desk.page("/admin/maintenance").await;
    assert!(page.contains("name=\"files\""), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_reads_only_the_folders_its_keeper_named() {
    let machine = tempfile::tempdir().unwrap();
    let place = |name: &str| {
        let folder = machine.path().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    };
    let (named, nightly, secret) = (place("export"), place("export/nightly"), place("secret"));
    std::fs::write(nightly.join("catalogue.csv"), table(20)).unwrap();
    std::fs::write(secret.join("catalogue.csv"), table(20)).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&secret, named.join("way_out")).unwrap();
    let on_server = |folders: Vec<PathBuf>| Desk {
        server: true,
        folders,
        ..Desk::default()
    };

    // Nobody named one: what to ask for is ready.
    let desk = Desktop::with(tempfile::tempdir().unwrap(), on_server(Vec::new()));
    desk.send("/admin/language", "language=en").await;
    let (_, page) = desk.page("/admin/new").await;
    assert!(page.contains("A folder on the server"), "{page}");
    let (_, page) = desk.page("/admin/folder").await;
    assert!(page.contains("folders = ["), "{page}");
    let at = |folder: &Path| format!("at={}", form_urlencoded(&folder.to_string_lossy()));
    let refused = "Here Silene only reads the folders named";
    let (_, page) = desk.send("/admin/folder", &at(&nightly)).await;
    assert!(page.contains(refused), "{page}");

    let desk = desk.again_on(on_server(vec![named.clone()]));
    let (_, page) = desk.page("/admin/folder").await;
    assert!(page.contains(">nightly<"), "{page}");
    assert!(!page.contains("way_out") && !page.contains("Folder above"));
    let above = named.join("..");
    let climbing = nightly.join("../../secret");
    for outside in [
        machine.path(),
        &secret,
        &above,
        &climbing,
        &named.join("way_out"),
    ] {
        if !outside.exists() {
            continue;
        }
        let address = format!("/admin/folder?{}", at(outside));
        let reply = ask(&desk.private, asking(&address)).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{outside:?}");
        // Typed where an address is asked for, it is no better.
        let (_, page) = desk.send("/admin/folder", &at(outside)).await;
        assert!(page.contains(refused), "{outside:?}: {page}");
        let (_, page) = desk
            .send("/admin/folder", &at(&outside.join("catalogue.csv")))
            .await;
        assert!(page.contains(refused), "{outside:?}: {page}");
    }
    let (_, page) = desk.page(&format!("/admin/folder?{}", at(&nightly))).await;
    assert!(
        page.contains("Folder above") && page.contains("1 file"),
        "{page}"
    );
    // Nor do the advanced settings tell which files the machine has.
    desk.send("/admin/expert", "on=1").await;
    std::fs::write(named.join("ours.pem"), "").unwrap();
    std::fs::write(secret.join("theirs.pem"), "").unwrap();
    for (file, expected) in [
        (secret.join("theirs.pem"), StatusCode::BAD_REQUEST),
        (secret.join("nowhere.pem"), StatusCode::BAD_REQUEST),
        (named.join("ours.pem"), StatusCode::SEE_OTHER),
    ] {
        let file = form_urlencoded(&file.to_string_lossy());
        let form = format!(
            "proof={}&ca_file={file}&pace=0&timeout=30&retries=3",
            desk.proof().await
        );
        let reply = ask(&desk.private, sending("/admin/expert/network", &form)).await;
        assert_eq!(reply.status, expected, "{file}: {}", reply.text);
    }
    let (at_step, _) = desk.send("/admin/folder", &at(&nightly)).await;
    let key = at_step.split('/').nth(3).unwrap().to_owned();
    let to = |step: &str| format!("/admin/s/{key}/{step}");
    desk.send(&to("columns"), COLUMNS).await;
    desk.send(&to("fields"), FIELDS).await;
    desk.send(&to("reach"), "site=Museum&reach=network").await;
    let (at_step, page) = desk.send(&to("publish"), "").await;
    assert_eq!(at_step, to("done"), "{page}");
    assert_eq!(desk.total().await, 18);

    // No longer named: no longer read, and what was public stays.
    let desk = desk.again_on(on_server(vec![secret]));
    let (_, page) = desk.send(&to("read"), "").await;
    assert!(page.contains(refused), "{page}");
    assert_eq!(desk.total().await, 18);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_copy_of_what_was_replaced_is_told_and_can_be_erased() {
    let now = std::time::SystemTime::UNIX_EPOCH.elapsed().unwrap();
    let in_30_days = now.as_secs() as i64 + 30 * 86_400;
    let desk = Desk {
        server: true,
        replaced: Mutex::new(Some(in_30_days)),
        ..Desk::default()
    };
    let desk = Desktop::with(tempfile::tempdir().unwrap(), desk);
    desk.publish(20).await;
    for address in ["/admin", "/admin/maintenance"] {
        let (_, page) = desk.page(address).await;
        assert!(page.contains("erased by itself in 30 days"), "{page}");
    }
    let (_, page) = desk.send("/admin/replaced/erase", "").await;
    assert!(!page.contains("Silene keeps a copy"), "{page}");
}

/// The conditions of each question asked.
type Asked = Arc<Mutex<Vec<String>>>;

/// An index of two records, one of them not public. It gives both whatever is
/// asked, as an engine that ignored the rules would.
async fn index() -> (String, Asked) {
    let (address, asked, _) = index_that_stops().await;
    (address, asked)
}

/// It answers nothing while the flag is up.
async fn index_that_stops() -> (String, Asked, Arc<AtomicBool>) {
    let asked = Asked::default();
    let log = asked.clone();
    let stopped = Arc::new(AtomicBool::default());
    let is_stopped = stopped.clone();
    let answer = move |uri: Uri, body: Bytes| async move {
        if is_stopped.load(Ordering::Relaxed) {
            return StatusCode::NOT_FOUND.into_response();
        }
        let question = String::from_utf8_lossy(&body).into_owned();
        let query = serde_json::from_slice::<serde_json::Value>(&body);
        let query = query.unwrap_or_default()["query"].to_string();
        log.lock().unwrap().push(query);
        let doc = |id: &str, title: &str, public: &str| {
            json!({"_id": id, "_source": {"id": id, "title": title, "maker": "Ada Fairlie",
                "public": public, "note": "CANARY"}})
        };
        let hits = json!([doc("1", "Teapot", "yes"), doc("2", "CANARY", "no")]);
        let hits = if uri.path().contains("scroll") {
            json!([])
        } else {
            hits
        };
        let mut out = json!({"_scroll_id": "s", "_shards": {"failed": 0},
            "hits": {"total": {"value": 1}, "hits": hits}});
        if uri.path().contains("_field_caps") {
            let exact = json!({"keyword": {"searchable": true, "aggregatable": true}});
            out = json!({"fields": {"id": exact, "title": exact, "maker": exact,
                "public": exact, "note": exact}});
        } else if question.contains("\"aggs\"") {
            let values = json!([{"key": "yes", "doc_count": 1}, {"key": "no", "doc_count": 1}]);
            out["aggregations"] = json!({"v": {"sum_other_doc_count": 0, "buckets": values}});
        }
        Json(out).into_response()
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let router = Router::new().fallback(answer);
    tokio::spawn(async { axum::serve(listener, router).await.unwrap() });
    (address, asked, stopped)
}

fn index_source(address: &str, direct: bool, fields: &[Field]) -> String {
    let columns = [
        ("id", Target::Id),
        ("title", Target::Title),
        ("maker", Target::Creator),
        ("public", Target::Visibility),
        ("note", Target::InternalNote),
    ];
    let mut connection = Connection::new(Kind::Elasticsearch, address);
    connection.options.direct = direct;
    connection.options.sets = vec!["objects".to_owned()];
    let mut policy = Policy::proposed(Domain::Museum);
    policy.fields = fields.iter().cloned().collect();
    let source = Source {
        key: "objects".to_owned(),
        name: "Objects".to_owned(),
        domain: Domain::Museum,
        connection,
        mapping: Some(Mapping {
            domain: Domain::Museum,
            public_values: vec!["yes".to_owned()],
            columns: columns.map(|(n, t)| (n.to_owned(), t.into())).into(),
        }),
        policy,
        schedule: Schedule::default(),
    };
    configuration(&source)
}

/// As the form of the expert pages takes it.
fn configuration(source: &Source) -> String {
    let source = toml::Value::try_from(source).unwrap();
    let sources = vec![toml::Table::from_iter([("source".to_owned(), source)])];
    let text = toml::Table::from_iter([
        ("format".to_owned(), 1.into()),
        ("source".to_owned(), sources.into()),
    ]);
    let text = toml::to_string(&text).unwrap();
    format!("text={}", form_urlencoded(&text))
}

fn form_urlencoded(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_asked_at_each_visit_follows_every_change_at_once() {
    let (address, asked) = index().await;
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    desk.send("/admin/expert", "on=1").await;
    let whole = [Field::Titles, Field::Identifiers, Field::Makers];
    let publish = "/admin/s/objects/publish";
    desk.import(&index_source(&address, true, &whole)).await;
    let (_, page) = desk.page("/admin/expert/s/objects").await;
    assert!(page.contains("copy nothing"), "{page}");
    let (at, page) = desk.send(publish, "").await;
    assert_eq!(at, "/admin/s/objects/done", "{page}");
    assert!(page.contains("Looked up at the source"), "{page}");

    let search = "/v1/search?source=objects&q=teapot";
    let found = desk.public(search).await;
    assert!(found.text.contains("Teapot") && found.text.contains("Fairlie"));
    assert!(!found.text.contains("CANARY"), "{}", found.text);
    let question = asked.lock().unwrap().last().unwrap().clone();
    assert!(
        question.contains("maker") && !question.contains("note"),
        "{question}"
    );

    // Closed, then open, then started again.
    desk.send("/admin/pause", "").await;
    let closed = desk.public(search).await;
    assert_eq!(closed.status, StatusCode::SERVICE_UNAVAILABLE);
    desk.send("/admin/open", "").await;
    let desk = desk.again();
    desk.page("/admin").await;
    for _ in 0..100 {
        if desk.public(search).await.text.contains("Teapot") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    // The makers are withdrawn: neither shown nor searched from the answer on.
    let fewer = index_source(&address, true, &whole[..2]);
    desk.import(&fewer).await;
    let (_, page) = desk.page("/admin/s/objects/preview").await;
    ask(&desk.private, sending(publish, &carried(&page, publish))).await;
    asked.lock().unwrap().clear();
    let text = desk.public(search).await.text;
    assert!(
        !text.contains("Fairlie") && !text.contains("CANARY"),
        "{text}"
    );
    assert!(!asked.lock().unwrap().concat().contains("maker"));
    let (_, page) = desk.page("/admin").await;
    assert!(page.contains("Looked up at the source"), "{page}");
    assert!(desk.public(search).await.text.contains("Teapot"));

    // One record hidden: neither given nor counted, though the engine goes on.
    asked.lock().unwrap().clear();
    let (_, pages) = hide(&desk, "objects_1", "").await;
    assert!(pages.contains("Teapot"), "{pages}");
    assert!(!desk.public(search).await.text.contains("Teapot"));
    let status = desk.public("/records/objects_1").await.status;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let question = asked.lock().unwrap().last().unwrap().clone();
    assert!(
        question.contains("\"must_not\":[{\"terms\":{\"id\":[\"1\"]"),
        "{question}"
    );
    desk.send("/admin/hidden/show", "id=objects_1").await;
    assert!(desk.public(search).await.text.contains("Teapot"));

    // Copied after all, then asked again: never both.
    desk.import(&index_source(&address, false, &whole)).await;
    desk.send(publish, "").await;
    assert_eq!(desk.total().await, 1);
    desk.import(&index_source(&address, true, &whole)).await;
    desk.send(publish, "").await;
    assert_eq!(desk.total().await, 0);
    assert!(desk.public(search).await.text.contains("Teapot"));

    desk.send("/admin/s/objects/remove", "").await;
    assert!(!desk.public(search).await.text.contains("Teapot"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_the_stored_records_cannot_answer_closes_the_catalogue() {
    let desk = Desktop::new();
    desk.publish(20).await;
    desk.send("/admin/s/objects/change", "").await;
    // Only the rows marked "no" may be seen after all.
    let columns = COLUMNS.replace("public_value:Public=yes", "public_value:Public=no");
    desk.send("/admin/s/objects/columns", &columns).await;
    desk.send("/admin/s/objects/fields", FIELDS).await;
    let (at, page) = desk.page("/admin/s/objects/preview").await;
    assert_eq!(at, "/admin/s/objects/preview", "{page}");
    std::fs::remove_file(desk.data.path().join("uploads/objects/objects.csv")).unwrap();

    let body = carried(&page, "/admin/s/objects/publish");
    let applied = sending("/admin/s/objects/publish", &body);
    ask(&desk.private, applied).await;
    let desk = desk.again();
    let closed = desk.public("/v1/search").await;
    assert_eq!(closed.status, StatusCode::SERVICE_UNAVAILABLE);
    // Reopening by hand does not lift it.
    desk.page("/admin").await;
    let (_, page) = desk.send("/admin/open", "").await;
    assert!(page.contains("/admin/s/objects/replace"), "{page}");
    let closed = desk.public("/v1/search").await;
    assert_eq!(closed.status, StatusCode::SERVICE_UNAVAILABLE);

    // Read at last, it leaves two records out of eighteen: is that right?
    let (_, page) = desk
        .upload("/admin/s/objects/replace", "new.csv", &table(20))
        .await;
    assert!(page.contains("/admin/s/objects/accept"), "{page}");
    let closed = desk.public("/v1/search").await;
    assert_eq!(closed.status, StatusCode::SERVICE_UNAVAILABLE);
    desk.send("/admin/s/objects/accept", "").await;
    assert_eq!(desk.total().await, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_catalogue_that_nearly_vanished_waits_for_a_yes() {
    let desk = Desktop::new();
    desk.publish(40).await;
    assert_eq!(desk.total().await, 36);
    let (_, page) = desk
        .upload("/admin/s/objects/replace", "new.csv", &table(4))
        .await;
    assert!(page.contains("/admin/s/objects/accept"), "{page}");
    assert!(page.contains("There would be 4 left."), "{page}");
    assert_eq!(desk.total().await, 36);

    let (_, page) = desk.send("/admin/s/objects/keep", "").await;
    assert!(!page.contains("/admin/s/objects/accept"), "{page}");
    assert_eq!(desk.total().await, 36);

    // The larger file is still the one that is read, and changed.
    let uploads = desk.data.path().join("uploads/objects");
    let kept = || std::fs::read_to_string(uploads.join("objects.csv")).unwrap();
    assert_eq!(kept(), table(40));
    desk.send("/admin/s/objects/change", "").await;
    let (_, page) = desk.page("/admin/s/objects/preview").await;
    assert!(page.contains("36 objects"), "{page}");
    desk.send("/admin/s/objects/drop", "").await;

    // Nor does a file nobody can read take its place.
    let (_, page) = desk
        .upload("/admin/s/objects/replace", "new.csv", "\0\u{1}\u{2}")
        .await;
    assert!(page.contains("role=\"alert\""), "{page}");
    assert_eq!((kept(), desk.total().await), (table(40), 36));

    desk.upload("/admin/s/objects/replace", "new.csv", &table(4))
        .await;
    // The answer may come another day.
    let desk = desk.again();
    let (_, page) = desk.send("/admin/s/objects/accept", "").await;
    assert_eq!(desk.total().await, 4, "{page}");
    assert_eq!(kept(), table(4));
}

#[tokio::test(flavor = "multi_thread")]
async fn every_column_that_may_say_who_sees_a_record_waits_for_an_answer() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    let mut table = "Inventory number;Title;Published;Confidential;On display\n".to_owned();
    for n in 1..=20 {
        let says = |of: usize| if n % of == 0 { "yes" } else { "no" };
        // Half of them are published, and one in five of these is confidential.
        table.push_str(&format!(
            "1990.{n};Teapot {n};{};{};{}\n",
            says(2),
            says(10),
            says(3)
        ));
    }
    desk.upload("/admin/new", "objects.csv", &table).await;
    let (_, page) = desk.send("/admin/s/objects/trade", "trade=museum").await;
    let row = |page: &str, column: &str| {
        let from = page.split(&format!("Column “{column}”")).nth(1).unwrap();
        from.split("</fieldset>").next().unwrap().to_owned()
    };
    let ticked = |column: &str| row(&page, column).matches(" checked").count();
    assert_eq!(ticked("Published"), 2, "it is one, and yes opens: {page}");
    assert_eq!(ticked("Confidential"), 1, "it is one, but what opens?");
    assert_eq!(ticked("On display"), 0, "it may not be one");

    let columns = "/admin/s/objects/columns";
    let base = "column:Inventory+number=inventory&column:Title=title&column:Published=ignore\
        &column:Confidential=ignore&column:On+display=on_display";
    let answer = |more: &str| format!("{base}&{more}");
    let published = "who:Published=yes&public_value:Published=yes";
    for more in [
        // One without an answer, or without its values.
        format!("{published}&who:Confidential=no"),
        format!("{published}&who:Confidential=yes&who:On+display=no"),
        "public_value:Published=yes&who:Confidential=no&who:On+display=no".to_owned(),
    ] {
        let body = format!("proof={}&{}", desk.proof().await, answer(&more));
        let reply = ask(&desk.private, sending(columns, &body)).await;
        assert_eq!(reply.status, StatusCode::OK, "{more}");
        assert!(reply.text.contains("role=\"alert\""), "{more}");
    }

    let all =
        format!("{published}&who:Confidential=yes&public_value:Confidential=no&who:On+display=no");
    desk.send(columns, &answer(&all)).await;
    let (_, page) = desk.page(columns).await;
    let no = "value=\"no\" checked";
    assert!(row(&page, "On display").contains(no), "{page}");
    assert!(!row(&page, "Published").contains("name=\"who:Published\" value=\"no\" checked"));

    desk.send("/admin/s/objects/fields", "field=titles&field=identifiers")
        .await;
    desk.send("/admin/s/objects/reach", "site=Museum&reach=computer")
        .await;
    let (at, page) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/done", "{page}");
    assert_eq!(desk.total().await, 8);

    // Changing something else later asks nothing again, and forgets nothing.
    desk.send("/admin/s/objects/change", "").await;
    let (_, page) = desk.page(columns).await;
    assert!(row(&page, "On display").contains(no), "{page}");
    desk.send(columns, &answer(&all)).await;
    desk.send("/admin/s/objects/fields", "field=titles&field=identifiers")
        .await;
    let (_, page) = desk.page("/admin/s/objects/preview").await;
    assert!(page.contains("8 objects"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_column_that_may_hide_records_is_asked_about_before_the_file_is_accepted() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    desk.publish(20).await;
    let with = |more: &dyn Fn(usize) -> (&'static str, &'static str), rows: usize| {
        let lines = table(rows);
        let mut out = String::new();
        for (n, line) in lines.lines().enumerate() {
            let (title, value) = more(n);
            out += &format!("{line};{}\n", if n == 0 { title } else { value });
        }
        out
    };
    let embargo = |n: usize| ("Confidential", if n % 2 == 1 { "yes" } else { "no" });
    let upload = "/admin/s/objects/replace";
    let (_, page) = desk.upload(upload, "new.csv", &with(&embargo, 24)).await;
    assert!(page.contains("A new column may say"), "{page}");
    assert!(page.contains("Column “Confidential”"), "{page}");
    assert_eq!(desk.total().await, 18, "what was public stays");
    let (_, page) = desk.send("/admin/s/objects/keep", "").await;
    assert!(!page.contains("Confidential"), "{page}");
    assert_eq!(desk.total().await, 18);

    desk.upload(upload, "new.csv", &with(&embargo, 24)).await;
    // Silene is stopped, and the question is still there.
    let desk = desk.again();
    let (at, page) = desk.send("/admin/s/objects/change", "to=columns").await;
    assert_eq!(at, "/admin/s/objects/columns");
    assert!(page.contains("name=\"who:Confidential\""), "{page}");
    // No way around it.
    let (at, _) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/columns");
    let answer = "&column:Confidential=ignore&who:Confidential=yes&public_value:Confidential=no";
    desk.send("/admin/s/objects/columns", &format!("{COLUMNS}{answer}"))
        .await;
    desk.send("/admin/s/objects/fields", FIELDS).await;
    let (at, page) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/done", "{page}");
    // The even ones, without the tenth and the twentieth.
    assert_eq!(desk.total().await, 10);

    // An answer nobody gave yet stays private, and is told until it is given.
    let later = |n: usize| ("Confidential", if n == 2 { "in 2030" } else { "no" });
    let (_, page) = desk.upload(upload, "new.csv", &with(&later, 20)).await;
    assert_eq!(desk.total().await, 17);
    assert!(page.contains("holds a new answer"), "{page}");
    assert!(page.contains("in 2030"), "{page}");
    let (_, page) = desk.send("/admin/s/objects/change", "to=columns").await;
    assert!(page.contains("in 2030 <span class=\"count\">new"), "{page}");
    desk.send("/admin/s/objects/columns", &format!("{COLUMNS}{answer}"))
        .await;
    desk.send("/admin/s/objects/fields", FIELDS).await;
    desk.send("/admin/s/objects/publish", "").await;
    let (_, page) = desk.page("/admin").await;
    assert!(!page.contains("in 2030"), "{page}");
    assert_eq!(desk.total().await, 17);

    // The columns that decided are gone.
    let plain = "Inventory number;Title\n1990.1;Teapot 1\n1990.2;Teapot 2\n";
    let (_, page) = desk.upload(upload, "new.csv", plain).await;
    assert!(page.contains("is gone, or empty"), "{page}");
    assert_eq!(desk.total().await, 17);
    let (_, page) = desk.send("/admin/s/objects/change", "to=columns").await;
    assert!(page.contains("It is meant"), "{page}");
    let gone = "column:Inventory+number=inventory&column:Title=title&column:Public=ignore\
        &who:Public=no&column:Confidential=ignore&who:Confidential=no";
    desk.send("/admin/s/objects/columns", gone).await;
    // Nothing says any more that the public may see them: this is asked too.
    let (at, page) = desk.send("/admin/s/objects/fields", FIELDS).await;
    assert_eq!(at, "/admin/s/objects/allowed", "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hidden_record_whose_number_changes_does_not_come_back_unseen() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    desk.publish(20).await;
    hide(&desk, "1990.3", "A family asked").await;
    assert_eq!(desk.total().await, 17);
    let renumbered = table(20).replace("1990.", "A-");
    let upload = "/admin/s/objects/replace";
    let (_, page) = desk.upload(upload, "new.csv", &renumbered).await;
    assert!(page.contains("no longer under their number"), "{page}");
    assert!(page.contains("1990.3") && page.contains("A family asked"));
    let teapot = desk.public("/v1/search?q=%22Teapot+3%22").await.text;
    assert!(!teapot.contains("A-3"), "{teapot}");
    assert_eq!(desk.total().await, 17);

    // The box cannot be passed by.
    let accept = "/admin/s/objects/accept";
    let body = format!("proof={}", desk.proof().await);
    let reply = ask(&desk.private, sending(accept, &body)).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(desk.total().await, 17);
    hide(&desk, "A-3", "").await;
    let (_, page) = desk.send(accept, "looked=yes").await;
    assert!(!page.contains("role=\"alert\""), "{page}");
    assert_eq!(desk.total().await, 17);
    assert!(
        desk.public("/v1/search?q=Teapot")
            .await
            .text
            .contains("A-4")
    );

    // The same when the catalogue moves to other software.
    let again = table(20).replace("1990.", "B-");
    let change = "--cut\r\nContent-Disposition: form-data; name=\"instead\"\r\n\r\nobjects\r\n";
    desk.upload_with("/admin/new", change, "other.csv", &again)
        .await;
    desk.send("/admin/s/objects/columns", COLUMNS).await;
    let (_, page) = desk.send("/admin/s/objects/fields", FIELDS).await;
    assert!(
        page.contains("1 record you have hidden could come back"),
        "{page}"
    );
    let body = format!("proof={}", desk.proof().await);
    let reply = ask(&desk.private, sending("/admin/s/objects/publish", &body)).await;
    assert!(reply.text.contains("then tick the box"), "{}", reply.text);
    assert_eq!(desk.total().await, 17);
    hide(&desk, "B-3", "").await;
    let (at, page) = desk.send("/admin/s/objects/publish", "looked=yes").await;
    assert_eq!(at, "/admin/s/objects/done", "{page}");
    assert_eq!(desk.total().await, 17);
    assert!(
        desk.public("/v1/search?q=Teapot")
            .await
            .text
            .contains("B-4")
    );
}

/// Stops, and waits like the program until nothing holds the store.
fn let_go(admin: AdminState, data: &TempDir) {
    admin.stop();
    admin.close();
    let end = Instant::now() + Duration::from_secs(5);
    while Store::is_open(data.path().join("silene.sqlite")) {
        assert!(Instant::now() < end, "something holds the store");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Puts a copy of the store in its place, as a restored backup does.
fn restore(desk: Desktop, copy: &Path) -> Desktop {
    put_back(desk, copy, false)
}

fn put_back(desk: Desktop, copy: &Path, agreed: bool) -> Desktop {
    let (current, public) = (desk.data.path().join("silene.sqlite"), desk.public);
    drop((public, desk.private));
    let compare = || admin::restored::compare(desk.data.path(), &current, copy, agreed);
    assert!(matches!(compare(), Err(silene_store::Error::InUse)));
    let_go(desk.admin, &desk.data);
    compare().unwrap();
    for beside in ["-wal", "-shm"] {
        std::fs::remove_file(current.with_extension(format!("sqlite{beside}"))).ok();
    }
    std::fs::copy(copy, &current).unwrap();
    Desktop::open(desk.data)
}

#[tokio::test(flavor = "multi_thread")]
async fn what_was_withdrawn_does_not_come_back_with_a_backup() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy.sqlite");
    desk.admin.store().backup_to(&copy).unwrap();
    let same = restore(desk, &copy);
    assert_eq!(same.admin.restored().unwrap(), None, "nothing to ask");
    assert_eq!(same.total().await, 18);

    let desk = same;
    desk.send("/admin/s/objects/change", "").await;
    let fewer = "field=titles&field=identifiers";
    desk.send("/admin/s/objects/fields", fewer).await;
    desk.send("/admin/s/objects/publish", "").await;
    desk.page("/admin").await;
    let records = "/v1/search?include=record&page_size=100";
    assert!(!desk.public(records).await.text.contains("Fairlie"));

    let desk = restore(desk, &copy).again();
    let closed = async |desk: &Desktop| {
        let status = desk.public(records).await.status;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    };
    closed(&desk).await;
    let asked = desk.admin.restored().unwrap().unwrap().sources;
    let [source] = &asked[..] else {
        panic!("{asked:?}")
    };
    let withdrawn = [Field::Descriptions, Field::Makers, Field::Materials];
    assert!(
        withdrawn.iter().all(|f| source.fields.contains(f)),
        "{source:?}"
    );
    assert_eq!(source.fields.len(), withdrawn.len(), "{source:?}");
    assert_eq!((source.records, source.new_records), (18, 18));

    let (at, page) = desk.page("/admin").await;
    assert_eq!(at, "/admin/restored");
    for text in [
        "objects.csv",
        "18 objects, 18 of them not shown this way",
        "Maker,",
    ] {
        assert!(page.contains(text), "{text}: {page}");
    }

    // Neither a reading nor another answer opens it.
    desk.send("/admin/s/objects/read", "").await;
    closed(&desk).await;
    desk.send("/admin/s/objects/change", "").await;
    desk.send("/admin/s/objects/fields", fewer).await;
    desk.send("/admin/s/objects/publish", "").await;
    closed(&desk).await;
    let asked = desk.admin.restored().unwrap().unwrap().sources;
    assert!(asked.iter().all(|s| s.fields.is_empty()), "{asked:?}");
    let (_, page) = desk.page("/admin").await;
    assert!(!page.contains("Maker"), "{page}");
    let (at, page) = desk.send("/admin/restored", "").await;
    assert_eq!(at, "/admin", "{page}");
    assert!(!desk.public(records).await.text.contains("Fairlie"));
    assert_eq!(desk.again().total().await, 18);
}

/// The page to hide a record, as someone uses it.
async fn hide(desk: &Desktop, says: &str, reason: &str) -> (String, String) {
    let says = format!(
        "proof={}&record={}",
        desk.proof().await,
        form_urlencoded(says)
    );
    let page = ask(&desk.private, sending("/admin/hidden/find", &says)).await;
    assert_eq!(page.status, StatusCode::OK, "{}", page.text);
    let page = page.text;
    let field = |name: &str| {
        let after = page.split(&format!("name=\"{name}\" value=\"")).nth(1);
        after.unwrap().split('"').next().unwrap().to_owned()
    };
    let (source, record) = (field("source"), field("record"));
    let form = format!(
        "source={source}&record={}&reason={}",
        form_urlencoded(&record),
        form_urlencoded(reason)
    );
    let (at, list) = desk.send("/admin/hidden/add", &form).await;
    (at, page + &list)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_is_hidden_from_its_address_until_a_person_shows_it() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let search = "/v1/search?q=teapot&page_size=100&include=record";
    let list: Value = serde_json::from_str(&desk.public(search).await.text).unwrap();
    let items = list["items"].as_array().unwrap();
    let item = items.iter().find(|i| i["title"] == "Teapot 7").unwrap();
    let id = item["id"].as_str().unwrap().to_owned();
    let address = format!("/records/{id}");
    let hidden = async |desk: &Desktop| {
        assert_eq!(desk.total().await, 17);
        assert!(!desk.public(search).await.text.contains("Teapot 7\""));
        let status = desk.public(&address).await.status;
        assert!(matches!(status, StatusCode::GONE | StatusCode::NOT_FOUND));
    };

    let whole = format!("https://catalogue.example.org{address}?lang=en");
    let (at, pages) = hide(&desk, &whole, "PRIVATE <b>reason</b>").await;
    assert_eq!(at, "/admin/hidden", "{pages}");
    for text in [
        "Teapot 7",
        "1990.7",
        "PRIVATE &lt;b&gt;reason",
        "What Silene cannot do",
    ] {
        assert!(pages.contains(text), "{text}: {pages}");
    }
    hidden(&desk).await;

    // Read again whole, its file replaced, its fields changed, started again.
    desk.upload("/admin/s/objects/replace", "new.csv", &table(20))
        .await;
    let (_, page) = desk.page("/admin").await;
    assert!(page.contains("1 record you have hidden"), "{page}");
    hidden(&desk).await;
    desk.send("/admin/s/objects/change", "").await;
    desk.send("/admin/s/objects/fields", "field=titles&field=identifiers")
        .await;
    desk.send("/admin/s/objects/publish", "").await;
    desk.page("/admin").await;
    hidden(&desk).await;
    let desk = desk.again();
    hidden(&desk).await;
    // A configuration does not show it either, and says which it is, not why.
    desk.send("/admin/expert", "on=1").await;
    let export = "/admin/expert/configuration.toml";
    let text = desk.page(export).await.1;
    assert!(text.contains("hidden = [\"1990.7\"]"), "{text}");
    assert!(!text.contains("PRIVATE"));
    let without = text.replace("hidden = [\"1990.7\"]", "");
    let without = format!("text={}", form_urlencoded(&without));
    desk.import(&without).await;
    desk.send("/admin/s/objects/publish", "").await;
    desk.page("/admin").await;
    hidden(&desk).await;
    let other = Desktop::new();
    other.publish(20).await;
    other.send("/admin/expert", "on=1").await;
    other
        .import(&format!("text={}", form_urlencoded(&text)))
        .await;
    other.send("/admin/s/objects/publish", "").await;
    other.page("/admin").await;
    let there = other.admin.store().hidden().unwrap();
    assert_eq!(there.len(), 1, "it follows the catalogue");
    assert!(!other.public(search).await.text.contains("Teapot 7\""));

    // By its own identifier; then ahead; then one nobody knows.
    let (_, pages) = hide(&desk, "1990.3", "").await;
    assert!(pages.contains("Teapot 3"), "{pages}");
    assert_eq!(desk.total().await, 16);
    let (_, pages) = hide(&desk, "1990.99", "").await;
    assert!(pages.contains("No record is published"), "{pages}");
    let proof = desk.proof().await;
    let nobody = format!("proof={proof}&record=https://x.example/records/other_1");
    let nobody = ask(&desk.private, sending("/admin/hidden/find", &nobody)).await;
    assert_eq!(nobody.status, StatusCode::NOT_FOUND);

    desk.send("/admin/hidden/show", &format!("id={id}")).await;
    let (_, page) = desk.page("/admin/hidden").await;
    assert!(
        !page.contains("1990.7") && page.contains("1990.3"),
        "{page}"
    );
    // Its file is read again right away.
    desk.page("/admin").await;
    assert_eq!(desk.total().await, 17);
    assert_eq!(desk.public(&address).await.status, StatusCode::OK);
}

/// Goes back to the first settings kept, from the page that asks.
async fn go_back_to_the_first(desk: &Desktop) {
    let first = "/admin/history/00000001";
    let (_, page) = desk.page(first).await;
    let seen = page.split("name=\"seen\" value=\"").nth(1).unwrap();
    let seen = format!("seen={}", seen.split('"').next().unwrap());
    let (at, page) = desk.send(first, &seen).await;
    assert_eq!(at, "/admin", "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_opens_while_nobody_knows_what_was_hidden() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    desk.publish(20).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy.sqlite");
    desk.admin.store().backup_to(&copy).unwrap();
    hide(&desk, "1990.3", "").await;

    // The store is damaged, and the person had agreed beforehand.
    let current = desk.data.path().join("silene.sqlite");
    drop((desk.public, desk.private));
    let_go(desk.admin, &desk.data);
    std::fs::write(&current, "a disk that dies".repeat(1000)).unwrap();
    let aside = elsewhere.path().join("compared.sqlite");
    std::fs::copy(&copy, &aside).unwrap();
    admin::restored::compare(desk.data.path(), &current, &aside, true).unwrap();
    std::fs::copy(&copy, &current).unwrap();
    let desk = Desktop::open(desk.data);
    let shut = desk.public("/v1/search").await.status;
    assert_eq!(shut, StatusCode::SERVICE_UNAVAILABLE);
    let (at, page) = desk.page("/admin").await;
    assert_eq!(at, "/admin/restored");
    assert!(page.contains("no longer knows which records"), "{page}");
    let body = format!("proof={}", desk.proof().await);
    let reply = ask(&desk.private, sending("/admin/restored", &body)).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    hide(&desk, "1990.3", "").await;
    desk.send("/admin/restored", "looked=yes").await;
    assert_eq!(desk.total().await, 17);

    // Nothing came back: it is asked once there is a catalogue again.
    desk.send("/admin/s/objects/remove", "").await;
    let desk = {
        let empty = tempfile::tempdir().unwrap();
        std::fs::write(empty.path().join("restored.json"), "{").unwrap();
        drop(desk);
        Desktop::open(empty)
    };
    desk.send("/admin/language", "language=en").await;
    desk.page("/admin").await;
    desk.prepare(20).await;
    let (at, page) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/restored", "{page}");
    assert!(page.contains("no longer knows which records"), "{page}");
    assert!(!page.contains("nothing more than before"), "{page}");
    let shut = desk.public("/v1/search").await.status;
    assert_eq!(shut, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test(flavor = "multi_thread")]
async fn going_back_to_older_settings_shows_no_hidden_record() {
    let (address, asked, _) = index_that_stops().await;
    let desk = from_index(&address).await;
    let everywhere = async |desk: &Desktop, shown: bool| {
        for form in [
            "/",
            "/?q=teapot",
            "/v1/search?q=teapot&include=record",
            "/v1/search?q=fairlie",
            "/v1/facets",
            "/v1/suggest?q=teap",
            "/v1/export/jsonl",
            "/v1/export/csv",
            "/v1/export/nt",
            "/v1/export/lido.xml",
            "/oai?verb=ListRecords&metadataPrefix=oai_dc",
            "/oai?verb=ListRecords&metadataPrefix=lido",
        ] {
            let reply = desk.public(form).await;
            assert_eq!(reply.status, StatusCode::OK, "{form}");
            let told = reply.text.contains("Teapot") || reply.text.contains("Fairlie");
            assert!(shown || !told, "{form}: {}", reply.text);
        }
        for form in ["", ".json", ".jsonld", ".ttl", ".dc.xml", ".lido.xml"] {
            let status = desk.public(&format!("/v1/records/objects_1{form}")).await;
            assert_eq!(status.status == StatusCode::OK, shown, "{form}");
        }
        assert_eq!(desk.total().await, u64::from(shown));
    };
    everywhere(&desk, true).await;
    // Another setting, so that there is one to go back to; then it is hidden.
    let titles = index_source(&address, false, &[Field::Titles]);
    desk.import(&titles).await;
    // Once its only record is hidden, the page has no button.
    let shown = desk.shown("/admin/s/objects/publish").await;
    desk.send("/admin/s/objects/publish", "").await;
    everywhere(&desk, true).await;
    hide(&desk, "objects_1", "").await;
    everywhere(&desk, false).await;

    go_back_to_the_first(&desk).await;
    desk.page("/admin").await;
    assert!(!asked.lock().unwrap().is_empty());
    everywhere(&desk, false).await;
    // Its source removed, given again under the same key, then gone back to.
    desk.send("/admin/s/objects/remove", "").await;
    desk.import(&titles).await;
    desk.send("/admin/s/objects/publish", &shown).await;
    desk.page("/admin").await;
    everywhere(&desk, false).await;
    desk.send("/admin/s/objects/remove", "").await;
    go_back_to_the_first(&desk).await;
    desk.page("/admin").await;
    everywhere(&desk, false).await;
    let (_, page) = desk.page("/admin/hidden").await;
    assert!(page.contains("/admin/hidden/show"), "{page}");

    // Shown again by a person, older settings do not hide it either.
    desk.import(&titles).await;
    desk.send("/admin/s/objects/publish", &shown).await;
    desk.send("/admin/hidden/show", "id=objects_1").await;
    everywhere(&desk, false).await;
    desk.send("/admin/s/objects/read", "").await;
    go_back_to_the_first(&desk).await;
    desk.page("/admin").await;
    everywhere(&desk, true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_does_not_show_what_was_hidden_since() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy.sqlite");
    desk.admin.store().backup_to(&copy).unwrap();
    hide(&desk, "1990.7", "A judge").await;
    assert_eq!(desk.total().await, 17);

    // Whether or not the person who restores it agreed beforehand.
    let desk = put_back(desk, &copy, false);
    assert_eq!(desk.admin.restored().unwrap(), None, "nothing to ask");
    assert_eq!(desk.total().await, 17);
    let desk = put_back(desk, &copy, true).again();
    assert_eq!(desk.total().await, 17);
    let hidden = desk.admin.store().hidden().unwrap();
    assert_eq!(hidden[0].reason.as_deref(), Some("A judge"));

    // On a computer that knows nothing of it, a person is asked.
    let desk = put_back(Desktop::new(), &copy, false);
    assert_eq!(desk.admin.restored().unwrap().unwrap().sources.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn agreed_beforehand_a_backup_is_public_but_the_network_stays_ours() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let theirs = desk.data.path().join("theirs.pem");
    std::fs::write(&theirs, "").unwrap();
    let theirs = theirs.to_string_lossy().into_owned();
    desk.send("/admin/expert", "on=1").await;
    let network = "/admin/expert/network";
    let form = format!("ca_file={theirs}&pace=0&timeout=30&retries=3");
    desk.send(network, &form).await;
    assert!(desk.page(network).await.1.contains("theirs.pem"));
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy.sqlite");
    desk.admin.store().backup_to(&copy).unwrap();
    desk.send(network, "pace=0&timeout=30&retries=3").await;
    desk.send("/admin/s/objects/remove", "").await;

    let desk = put_back(desk, &copy, true);
    assert_eq!(desk.admin.restored().unwrap(), None);
    assert_eq!(desk.total().await, 18);
    let desk = desk.again();
    assert_eq!(desk.total().await, 18);
    assert!(!desk.page(network).await.1.contains("theirs.pem"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_source_does_not_come_back_with_a_backup() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy.sqlite");
    desk.admin.store().backup_to(&copy).unwrap();
    desk.send("/admin/s/objects/remove", "").await;

    let desk = restore(desk, &copy);
    let status = desk.public("/v1/search").await.status;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let asked = desk.admin.restored().unwrap().unwrap().sources;
    assert_eq!(asked.len(), 1);
    assert_eq!((asked[0].records, asked[0].fields.len()), (18, 5));
    // Removed again rather than opened: nothing is left to agree to, and the
    // next catalogue opens by its own steps.
    let (at, _) = desk.send("/admin/s/objects/remove", "").await;
    assert_eq!(at, "/admin/new");
    assert_eq!(desk.admin.restored().unwrap(), None);
    desk.publish(10).await;
    assert_eq!(desk.total().await, 9);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_catalogue_is_gone_from_everywhere() {
    let desk = Desktop::new();
    desk.publish(20).await;
    desk.send("/admin/s/objects/remove", "").await;
    let closed = desk.public("/v1/search").await;
    assert_eq!(closed.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(!desk.data.path().join("uploads/objects").exists());
}

/// Every address of the private side that changes something.
fn posts() -> Vec<String> {
    let code = [
        include_str!("../src/admin/dashboard.rs"),
        include_str!("../src/admin/expert.rs"),
        include_str!("../src/admin/hidden.rs"),
        include_str!("../src/admin/history.rs"),
        include_str!("../src/admin/links.rs"),
        include_str!("../src/admin/online.rs"),
        include_str!("../src/admin/preview.rs"),
        include_str!("../src/admin/setup.rs"),
        include_str!("../src/admin/upkeep.rs"),
    ];
    let routes = code.iter().flat_map(|c| c.split(".route(").skip(1));
    routes
        .filter(|r| {
            let handlers = r.split(".route(").next().unwrap_or_default();
            let handlers = handlers.split('}').take(4).collect::<String>();
            handlers.contains("post(") || handlers.contains("merge(")
        })
        .map(|r| {
            let path = r.split('"').nth(1).unwrap();
            path.replace("{key}", "objects")
                .replace("{step}", "fields")
                .replace("{slot}", "material")
                .replace("{number}", "00000001")
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_changes_without_the_proof() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let posts = posts();
    assert!(posts.len() > 30, "{posts:?}");
    for address in posts {
        for proof in ["", "proof=0000", "word=erase&proof="] {
            let plain = sending(&address, proof);
            let mut form = Request::post(&address)
                .header(header::CONTENT_TYPE, "multipart/form-data; boundary=cut")
                .body(Body::from(
                    "--cut\r\nContent-Disposition: form-data; name=\"proof\"\r\n\r\n0\r\n--cut--\r\n",
                ))
                .unwrap();
            form.headers_mut()
                .insert(header::ACCEPT_LANGUAGE, "en".parse().unwrap());
            for request in [plain, form] {
                let reply = ask(&desk.private, request).await;
                assert!(
                    reply.status.is_client_error(),
                    "{address}: {}",
                    reply.status
                );
            }
        }
    }
    assert_eq!(desk.total().await, 18);
}

/// A site on this computer.
async fn serve<F: Future<Output = Response> + Send + 'static>(
    answer: fn(Uri, HeaderMap) -> F,
) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let app = Router::new().fallback(answer);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    address
}

/// A digital library on Omeka S.
async fn omeka(uri: Uri, _: HeaderMap) -> Response {
    if uri.path() == "/" {
        return Html("<html><title>Library</title></html>").into_response();
    }
    match uri.path() {
        "/api/items" => {}
        "/api/item_sets" | "/api/sites" => return Json(json!([])).into_response(),
        _ => return StatusCode::NOT_FOUND.into_response(),
    }
    let title = json!([{"type": "literal", "property_label": "Title", "is_public": true,
        "@value": "The weaver"}]);
    let item = json!({"o:id": 1, "o:is_public": true, "o:title": "The weaver",
        "dcterms:title": title});
    let later = uri.query().unwrap_or_default().split('&');
    let later = later
        .filter_map(|p| p.strip_prefix("page="))
        .any(|n| n != "1");
    Json(if later { json!([]) } else { json!([item]) }).into_response()
}

/// A museum's page in a portal of museum-digital, constructed.
async fn portal(uri: Uri, _: HeaderMap) -> Response {
    match uri.path() {
        "/oai" => repository(&uri, 1..=3, ""),
        "/" => {
            Html("<a href=\"https://hessen.museum-digital.de/objects\">Objects</a>").into_response()
        }
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// A photo library that asks for a key.
async fn guarded(uri: Uri, headers: HeaderMap) -> Response {
    photo_library(&uri, &headers, "OAuth CANARY-secret")
}

static KEY_CHANGED: AtomicBool = AtomicBool::new(false);

/// The same, where someone gives another key one day.
async fn rekeyed(uri: Uri, headers: HeaderMap) -> Response {
    let changed = KEY_CHANGED.load(Ordering::Relaxed);
    let key = if changed {
        "OAuth CANARY-two"
    } else {
        "OAuth CANARY-one"
    };
    photo_library(&uri, &headers, key)
}

fn photo_library(uri: &Uri, headers: &HeaderMap, key: &str) -> Response {
    if !uri.path().starts_with("/api/") {
        return Html("<html><title>Phraseanet</title><body>phraseanet</body></html>")
            .into_response();
    }
    let known = headers.get(header::AUTHORIZATION).is_some_and(|v| v == key);
    if !known {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let first = !uri.query().unwrap_or_default().contains("offset_start=1");
    let caption = json!([{"name": "Title", "value": "The weaver"}]);
    let row = json!({"databox_id": 1, "record_id": 42, "caption": caption});
    let rows = if first { vec![row] } else { Vec::new() };
    Json(json!({"meta": {"http_code": 200}, "response": {
            "offset_start": 0, "per_page": 100, "total_results": 1, "results": rows}}))
    .into_response()
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_was_tried_is_called_certified() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    let (_, page) = desk.connect(&serve(omeka).await).await;
    let said = "Certified versions of this software: 4.1.1, 4.2.1. Others have not been tried.";
    assert!(page.contains("Recognised: Omeka S"), "{page}");
    assert!(page.contains(said), "{page}");

    let (_, page) = desk.connect(&serve(portal).await).await;
    assert!(page.contains("Recognised: museum-digital"), "{page}");
    assert!(!page.contains("Certified"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_is_tried_at_once_and_never_shown_again() {
    let desk = Desktop::new();
    let address = serve(guarded).await;
    let (draft, page) = desk.connect(&address).await;
    assert!(page.contains(&format!("{draft}/account")), "{page}");

    let account = format!("{draft}/account");
    let (_, page) = desk.send(&account, "secret=CANARY-wrong").await;
    assert!(page.contains(&account), "asked again: {page}");
    assert!(!page.contains("CANARY"), "{page}");
    let (at, page) = desk.send(&account, "secret=CANARY-secret").await;
    assert_eq!(at, format!("{draft}/columns"), "{page}");

    desk.send("/admin/expert", "on=1").await;
    let key = draft.rsplit('/').next().unwrap();
    for address in [
        format!("{draft}/columns"),
        format!("/admin/expert/s/{key}"),
        "/admin/expert".to_owned(),
        "/admin/expert/configuration".to_owned(),
        "/admin/expert/configuration/file".to_owned(),
        "/admin/expert/network".to_owned(),
    ] {
        let reply = ask(&desk.private, asking(&address)).await;
        assert!(!reply.text.contains("CANARY"), "{address}");
    }
    let place = desk.data.path().join(admin::SECRETS);
    assert!(std::fs::read_to_string(&place).unwrap().contains("CANARY"));
    let store = std::fs::read(desk.data.path().join("silene.sqlite")).unwrap();
    let journal = std::fs::read(desk.data.path().join("silene.sqlite-wal")).unwrap_or_default();
    for bytes in [store, journal] {
        assert!(!bytes.windows(6).any(|w| w == b"CANARY"));
    }
    // Given up: the password goes with the rest.
    desk.send(&format!("{draft}/drop"), "").await;
    assert!(!std::fs::read_to_string(&place).unwrap().contains("CANARY"));
}

/// As a page writes an address.
fn in_page(text: &str) -> String {
    text.replace('/', "&#x2f;")
}

/// What was sent to this address, as `authorization`.
async fn listening() -> (String, Arc<Mutex<Vec<String>>>) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let ear = heard.clone();
    let answer = async move |uri: Uri, headers: HeaderMap| {
        let all = headers
            .iter()
            .map(|(name, value)| format!("{name}: {value:?}"));
        ear.lock().unwrap().push(all.collect::<Vec<_>>().join("\n"));
        guarded(uri, headers).await
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/", listener.local_addr().unwrap());
    let app = Router::new().fallback(answer);
    tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
    (address, heard)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_can_be_changed_at_any_time_and_a_wrong_one_breaks_nothing() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    let (place, _) = desk.connect(&serve(rekeyed).await).await;
    let to = |step: &str| format!("{place}/{step}");
    desk.send(&to("account"), "secret=CANARY-one").await;
    desk.send(&to("columns"), "column:Title=title").await;
    let only_titles = "field=titles";
    desk.send(&to("fields"), only_titles).await;
    desk.send(&to("allowed"), "allowed=yes").await;
    desk.send(&to("reach"), "site=Studio&reach=computer").await;
    let (at, page) = desk.send(&to("publish"), "").await;
    assert_eq!(at, to("done"), "{page}");
    let (_, page) = desk.page(&to("origin")).await;
    assert!(page.contains("Change the account"), "{page}");

    // A slip of the finger: the account in force still serves.
    let (_, page) = desk.send(&to("account"), "secret=CANARY-slip").await;
    assert!(page.contains("name=\"secret\""), "{page}");
    desk.send(&to("drop"), "").await;
    let (_, page) = desk.send(&to("read"), "").await;
    assert!(!page.contains("role=\"alert\""), "{page}");

    KEY_CHANGED.store(true, Ordering::Relaxed);
    let (_, page) = desk.send(&to("read"), "").await;
    assert!(page.contains("role=\"alert\""), "{page}");
    let (at, page) = desk.send(&to("account"), "secret=CANARY-two").await;
    assert_eq!(at, "/admin");
    assert!(!page.contains("role=\"alert\""), "{page}");
    // Nothing else has changed.
    let key = place.rsplit('/').next().unwrap();
    let kept: Value = desk
        .admin
        .store()
        .state_get("source", key)
        .unwrap()
        .unwrap();
    assert_eq!(kept["source"]["policy"]["fields"], json!(["titles"]));
    assert_eq!(kept["source"]["connection"]["credential"], json!(key));
    let secrets = std::fs::read_to_string(desk.data.path().join(admin::SECRETS)).unwrap();
    assert!(secrets.contains("CANARY-two"));
    for old in ["CANARY-one", "CANARY-slip"] {
        assert!(!secrets.contains(old), "{old} is forgotten");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_never_follows_a_source_to_another_address() {
    let desk = Desktop::new();
    let (draft, _) = desk.connect(&serve(guarded).await).await;
    let key = draft.rsplit('/').next().unwrap().to_owned();
    desk.send(&format!("{draft}/account"), "secret=CANARY-secret")
        .await;
    let mut taken = desk
        .admin
        .store()
        .state_get::<Value>("draft", &key)
        .unwrap()
        .unwrap();

    // The store of a forged backup: same source, same account, elsewhere.
    let (elsewhere, heard) = listening().await;
    let mut source = taken["source"].take();
    assert_eq!(source["connection"]["credential"], json!(key));
    source["connection"]["address"] = json!(elsewhere);
    let kept = json!({"source": source, "software": null, "file": null, "account": "key"});
    let store = desk.admin.store();
    store.state_set("source", &key, &kept).unwrap();
    store.state_delete("draft", &key).unwrap();
    let desk = desk.again();
    let (_, page) = desk.send(&format!("{draft}/read"), "").await;
    assert!(page.contains("value=\"account\""), "asked again: {page}");

    // The page says where it would go, before it is typed.
    let (_, page) = desk.send(&format!("{draft}/change"), "to=account").await;
    assert!(
        page.contains(&in_page(&format!("only be sent to {elsewhere}"))),
        "{page}"
    );
    assert!(!page.contains("name=\"user\""), "a key, as before: {page}");
    assert!(!heard.lock().unwrap().concat().contains("CANARY"));
    desk.send(&format!("{draft}/account"), "secret=CANARY-secret")
        .await;
    assert!(
        heard.lock().unwrap().concat().contains("CANARY"),
        "it was given"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_configuration_sets_up_no_computer_and_reads_nothing_before_a_yes() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    desk.send("/admin/expert", "on=1").await;
    let (address, heard) = listening().await;
    let text = format!(
        "format = 1\nbrowser = \"/tmp/evil\"\n[network]\nproxy = \"http://evil.example\"\n\
         [[source]]\n[source.source]\nkey = \"objects\"\nname = \"\"\ndomain = \"museum\"\n\
         [source.source.connection]\nkind = \"phraseanet\"\naddress = \"{address}\"\n\
         internal = true\ncredential = \"network.proxy\"\n"
    );
    let body = format!(
        "proof={}&text={}",
        desk.proof().await,
        form_urlencoded(&text)
    );
    let import = "/admin/expert/configuration";
    let page = ask(&desk.private, sending(import, &body)).await.text;
    assert!(
        page.contains("not a catalogue: browser, network."),
        "{page}"
    );
    assert!(page.contains("Accounts to give again: objects"), "{page}");
    assert!(
        desk.admin
            .store()
            .state_get::<Value>("admin", "prefs")
            .unwrap()
            .unwrap()["network"]["proxy"]
            .is_null()
    );

    let (_, page) = desk.page("/admin/s/objects").await;
    assert!(
        page.contains(&in_page(&format!("asks Silene to read {address}"))),
        "{page}"
    );
    let (at, _) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects");
    assert!(heard.lock().unwrap().is_empty(), "nothing was read");
}

#[tokio::test(flavor = "multi_thread")]
async fn private_pages_are_not_kept_nor_run_anything_foreign() {
    let desk = Desktop::new();
    let answer = desk.private.clone().oneshot(asking("/admin/new")).await;
    let answer = answer.unwrap();
    let policy = &answer.headers()[header::CONTENT_SECURITY_POLICY];
    assert!(!policy.to_str().unwrap().contains("unsafe"));
    assert_eq!(answer.headers()[header::CACHE_CONTROL], "no-store");
    let missing = Request::builder()
        .method(Method::GET)
        .uri("/admin/nowhere")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        ask(&desk.private, missing).await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_configuration_names_no_file_outside_the_data() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let outside = desk.data.path().join("mine.txt");
    std::fs::write(&outside, "mine").unwrap();
    let (_, text) = desk.page("/admin/expert/configuration.toml").await;
    for name in ["../../mine.txt", &outside.to_string_lossy()] {
        let changed = text.replace("file = \"objects.csv\"", &format!("file = '{name}'"));
        assert_ne!(changed, text, "{text}");
        let body = format!("text={}", form_urlencoded(&changed));
        desk.import(&body).await;
        desk.send("/admin/s/objects/publish", "").await;
        let proof = desk.proof().await;
        let body = format!(
            "--cut\r\nContent-Disposition: form-data; name=\"proof\"\r\n\r\n{proof}\r\n\
             --cut\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.csv\"\r\n\r\n\
             theirs\r\n--cut--\r\n"
        );
        let request = Request::post("/admin/s/objects/replace")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=cut")
            .body(Body::from(body))
            .unwrap();
        ask(&desk.private, request).await;
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "mine", "{name}");
    }
}

/// The catalogue of two records, one of them not public, read from an index.
async fn from_index(address: &str) -> Desktop {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    desk.send("/admin/expert", "on=1").await;
    let whole = [Field::Titles, Field::Identifiers, Field::Makers];
    desk.import(&index_source(address, false, &whole)).await;
    let (at, page) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/done", "{page}");
    desk.send("/admin/search-page", "on=1").await;
    desk
}

/// The page where visitors search is a choice, made in one place.
#[tokio::test(flavor = "multi_thread")]
async fn the_search_page_is_opened_and_closed_by_the_institution() {
    let (address, _, _) = index_that_stops().await;
    let desk = from_index(&address).await;
    let searches = async |desk: &Desktop| {
        let page = desk.public("/").await.text;
        assert!(page.contains("</html>"), "{page}");
        page.contains("name=\"q\"")
    };
    assert!(searches(&desk).await);
    let (_, page) = desk.page("/admin/maintenance").await;
    assert!(page.contains("Close the search page"), "{page}");

    let (at, page) = desk.send("/admin/search-page", "").await;
    assert!(at.starts_with("/admin/maintenance"), "{at}");
    assert!(page.contains("Open the search page"), "{page}");
    assert!(!searches(&desk).await);
    let (_, page) = desk.page("/admin/s/objects/done").await;
    assert!(page.contains("/admin/maintenance#search-page"), "{page}");
    let (_, page) = desk.page("/admin/history").await;
    assert!(page.contains("Search page for visitors"), "{page}");
    // The data stay where programs take them.
    let found = desk.public("/v1/search?q=teapot").await;
    assert!(found.text.contains("Teapot"), "{}", found.text);
}

/// Nothing is asked of whoever only publishes data.
#[tokio::test(flavor = "multi_thread")]
async fn a_new_installation_has_no_search_page() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    let (_, page) = desk.page("/admin/maintenance").await;
    assert!(page.contains("Open the search page"), "{page}");
}

/// By every public way, the record is there or it is not. The canary never is.
async fn shows(desk: &Desktop, record: &str, is_there: bool) {
    for address in [
        record,
        "/?q=teapot",
        "/v1/search?q=teapot",
        "/v1/search?source=objects",
        "/v1/export/jsonl",
        "/v1/export/csv",
        "/oai?verb=ListRecords&metadataPrefix=oai_dc",
    ] {
        let text = desk.public(address).await.text;
        assert!(!text.contains("CANARY"), "{address}: {text}");
        // A harvester must not believe that they were all removed.
        assert!(!text.contains("deleted"), "{address}: {text}");
        assert_eq!(text.contains("Teapot"), is_there, "{address}: {text}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_stays_silent_is_told_then_no_longer_shown_until_it_answers() {
    let (address, _, stopped) = index_that_stops().await;
    let desk = from_index(&address).await;
    let read = "/admin/s/objects/read";
    let since = "has not been able to read this catalogue since";
    stopped.store(true, Ordering::Relaxed);

    desk.wait(47);
    let (_, page) = desk.send(read, "").await;
    assert!(
        page.contains("role=\"alert\"") && !page.contains(since),
        "{page}"
    );
    desk.wait(2);
    let (_, page) = desk.send(read, "").await;
    assert!(page.contains(since), "{page}");
    assert!(page.contains("no longer be shown from"), "{page}");
    let found = desk.public("/v1/search?q=teapot").await.text;
    let found: Value = serde_json::from_str(&found).unwrap();
    let record = format!("/records/{}", found["items"][0]["id"].as_str().unwrap());
    shows(&desk, &record, true).await;

    // Silene was stopped as well: closed before the first page.
    desk.wait(29 * 24);
    let desk = desk.again();
    shows(&desk, &record, false).await;
    let (_, page) = desk.page("/admin").await;
    assert!(page.contains("Your catalogue is no longer shown"), "{page}");
    let desk = desk.again();
    shows(&desk, &record, false).await;

    stopped.store(false, Ordering::Relaxed);
    let (_, page) = desk.send(read, "").await;
    assert!(!page.contains(since), "{page}");
    // A harvester is given the seconds that are over.
    desk.wait(1);
    shows(&desk, &record, true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_sent_and_a_source_shown_for_ever_do_not_grow_old() {
    let desk = Desktop::new();
    desk.publish(20).await;
    desk.wait(100 * 24);
    let desk = desk.again();
    assert_eq!(desk.total().await, 18);

    let (address, _, stopped) = index_that_stops().await;
    let desk = from_index(&address).await;
    let setting = |days: u8| form_urlencoded(&format!("shown_for_days = {days}\n"));
    let source = index_source(&address, false, &[Field::Titles]);
    assert!(source.contains(&setting(30)));
    desk.import(&source.replace(&setting(30), &setting(0)))
        .await;
    desk.send("/admin/s/objects/publish", "").await;
    stopped.store(true, Ordering::Relaxed);
    desk.wait(100 * 24);
    let desk = desk.again();
    assert_eq!(desk.total().await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn going_back_asks_before_it_shows_more_and_revives_no_key() {
    let (address, ..) = index_that_stops().await;
    let desk = from_index(&address).await;
    let key = format!("proof={}&name=reader&per_minute=60", desk.proof().await);
    let added = ask(&desk.private, sending("/admin/expert/key", &key)).await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text);
    let search = "/v1/search?q=teapot";
    assert!(desk.public(search).await.text.contains("Fairlie"));

    desk.import(&index_source(&address, false, &[Field::Titles]))
        .await;
    desk.send("/admin/s/objects/publish", "").await;
    assert!(!desk.public(search).await.text.contains("Fairlie"));
    let (_, page) = desk.page("/admin/history").await;
    assert!(page.contains("no longer published: "), "{page}");

    let first = "/admin/history/00000001";
    let (_, page) = desk.page(first).await;
    assert!(page.contains("This would become public again"), "{page}");
    assert!(page.contains("Inventory number, Maker"), "{page}");
    assert!(!desk.public(search).await.text.contains("Fairlie"));
    // Drawn before another change: the person sees the page again.
    let (at, _) = desk.send(first, "seen=00000001").await;
    assert_eq!(at, first);
    let seen = page.split("name=\"seen\" value=\"").nth(1).unwrap();
    let seen = format!("seen={}", seen.split('"').next().unwrap());
    let (at, _) = desk.send(first, &seen).await;
    assert_eq!(at, "/admin");
    let text = desk.public(search).await.text;
    assert!(
        text.contains("Fairlie") && !text.contains("CANARY"),
        "{text}"
    );

    // Removed, it comes back; closed, it stays closed.
    desk.send("/admin/s/objects/remove", "").await;
    let (_, page) = desk.page("/admin/history").await;
    assert!(page.contains("catalogue removed"), "{page}");
    let kept = desk.admin.store().state_list::<Value>("history").unwrap();
    let last = format!("seen={}", kept.last().unwrap().0);
    desk.send(first, &last).await;
    assert!(desk.public(search).await.text.contains("Fairlie"));
    assert!(kept.iter().all(|v| v.1["site"]["keys"] == json!([])));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_file_does_not_come_back_and_twenty_changes_are_kept() {
    let desk = Desktop::new();
    desk.publish(20).await;
    desk.send("/admin/s/objects/remove", "").await;
    let (_, page) = desk.page("/admin/history/00000001").await;
    assert!(page.contains("its file was erased: objects.csv"), "{page}");
    assert!(page.contains("Nothing would change"), "{page}");

    desk.publish(20).await;
    for n in 0..30 {
        let contact = format!("contact=a{n}@museum.example");
        desk.send("/admin/contact", &contact).await;
    }
    let (_, page) = desk.page("/admin/history").await;
    assert_eq!(page.matches("Contact address").count(), 20, "{page}");
    assert!(!page.contains("catalogue added"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_read_without_room() {
    let (address, ..) = index_that_stops().await;
    let free = Arc::new(Mutex::new(Some(100_000_000)));
    let desk = from_index(&address).await;
    let ahead = desk.ahead.clone();
    let desk = desk.again_on(Desk {
        free: free.clone(),
        ..Desk::default()
    });
    let (_, page) = desk.send("/admin/s/objects/read", "").await;
    assert!(page.contains("almost no room left"), "{page}");
    assert!(page.contains("Only 100\u{a0}MB are free"), "{page}");
    assert_eq!(desk.total().await, 1);
    *free.lock().unwrap() = Some(50_000_000_000);
    ahead.fetch_add(3600, Ordering::Relaxed);
    let (_, page) = desk.send("/admin/s/objects/read", "").await;
    assert!(
        !page.contains("room left") && !page.contains("are free"),
        "{page}"
    );
    let (_, page) = desk.page("/admin/maintenance").await;
    assert!(page.contains("50\u{a0}GB"), "{page}");
}

/// Whether the museum has just tied a person with a new word.
static DELETED: AtomicBool = AtomicBool::new(false);

/// A repository that forgets what it deletes, and does not say so.
async fn forgetful(uri: Uri, _: HeaderMap) -> Response {
    let left = if DELETED.load(Ordering::Relaxed) {
        2
    } else {
        3
    };
    repository(&uri, 1..=left, "")
}

fn repository(uri: &Uri, held: std::ops::RangeInclusive<u8>, more: &str) -> Response {
    let asked = uri.query().unwrap_or_default();
    let record = |n: u8| {
        format!(
            "<record><header><identifier>oai:l:{n}</identifier><datestamp>2020-01-01</datestamp>\
             </header><metadata><oai_dc:dc xmlns:oai_dc=\"http://www.openarchives.org/OAI/2.0/oai_dc/\" \
             xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>Letter {n}</dc:title>\
             </oai_dc:dc></metadata></record>"
        )
    };
    let body = if asked.contains("Identify") {
        "<Identify><repositoryName>Letters</repositoryName><baseURL>http://l/oai</baseURL>\
         <protocolVersion>2.0</protocolVersion><adminEmail>a@l.example</adminEmail>\
         <earliestDatestamp>2020-01-01</earliestDatestamp><deletedRecord>no</deletedRecord>\
         <granularity>YYYY-MM-DD</granularity></Identify>"
            .to_owned()
    } else if asked.contains("ListMetadataFormats") {
        "<ListMetadataFormats><metadataFormat><metadataPrefix>oai_dc</metadataPrefix><schema>s</schema>\
         <metadataNamespace>http://www.openarchives.org/OAI/2.0/oai_dc/</metadataNamespace>\
         </metadataFormat></ListMetadataFormats>"
            .to_owned()
    } else if !asked.contains("ListRecords") {
        "<error code=\"noSetHierarchy\">none</error>".to_owned()
    } else if asked.contains("from=") {
        "<error code=\"noRecordsMatch\">none</error>".to_owned()
    } else {
        let records: String = held.map(record).collect();
        format!("<ListRecords>{records}{more}</ListRecords>")
    };
    let page = format!(
        "<?xml version=\"1.0\"?><OAI-PMH xmlns=\"http://www.openarchives.org/OAI/2.0/\">\
         <responseDate>2026-12-22T00:00:00Z</responseDate><request>http://l/oai</request>{body}</OAI-PMH>"
    );
    ([(header::CONTENT_TYPE, "text/xml")], page).into_response()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_deleted_without_a_word_goes_when_everything_is_read() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    let address = format!("{}oai", serve(forgetful).await);
    let mut policy = Policy::proposed(Domain::Library);
    policy.unknown_visibility_is_public = true;
    let source = Source {
        key: "objects".to_owned(),
        name: "Letters".to_owned(),
        domain: Domain::Library,
        connection: Connection::new(Kind::OaiPmh, address),
        mapping: None,
        policy,
        schedule: Schedule::default(),
    };
    desk.send("/admin/expert", "on=1").await;
    desk.import(&configuration(&source)).await;
    let (at, page) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/done", "{page}");
    assert_eq!(desk.total().await, 3);

    DELETED.store(true, Ordering::Relaxed);
    desk.send("/admin/s/objects/read", "").await;
    assert_eq!(desk.total().await, 3, "the source did not tell");
    let (_, page) = desk.page("/admin/s/objects/origin").await;
    assert!(page.contains("Read everything again"), "{page}");
    desk.send("/admin/s/objects/read_all", "").await;
    assert_eq!(desk.total().await, 2);
}

async fn thousands(uri: Uri, _: HeaderMap) -> Response {
    let more = "<resumptionToken completeListSize=\"1200000\">next</resumptionToken>";
    repository(&uri, 1..=60, more)
}

async fn nobody_counted(uri: Uri, _: HeaderMap) -> Response {
    repository(&uri, 1..=60, "<resumptionToken>next</resumptionToken>")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_preview_says_what_reading_everything_will_take() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    let preview = async |address: String| {
        let source = Source {
            key: "objects".to_owned(),
            name: "Letters".to_owned(),
            domain: Domain::Library,
            connection: Connection::new(Kind::OaiPmh, address),
            mapping: None,
            policy: Policy::proposed(Domain::Library),
            schedule: Schedule::default(),
        };
        desk.import(&configuration(&source)).await;
        desk.page("/admin/s/objects/preview").await.1
    };
    let page = preview(format!("{}oai", serve(thousands).await)).await;
    assert!(page.contains("Silene will read 1,200,000 records. It will take"));
    assert!(page.contains("It will need at most"), "{page}");
    let page = preview(format!("{}oai", serve(nobody_counted).await)).await;
    assert!(page.contains("cannot tell beforehand"), "{page}");
    assert!(!page.contains("will need at most"), "{page}");
}

async fn letters(uri: Uri, _: HeaderMap) -> Response {
    repository(&uri, 1..=3, "")
}

async fn postcards(uri: Uri, _: HeaderMap) -> Response {
    repository(&uri, 4..=6, "")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_catalogue_that_moves_keeps_its_choices_and_its_public_addresses() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    let mut policy = Policy::proposed(Domain::Library);
    policy.unknown_visibility_is_public = true;
    policy.fields = [Field::Titles].into();
    let source = Source {
        key: "objects".to_owned(),
        name: "Our letters".to_owned(),
        domain: Domain::Library,
        connection: Connection::new(Kind::OaiPmh, format!("{}oai", serve(letters).await)),
        mapping: None,
        policy,
        schedule: Schedule {
            shown_for_days: 7,
            ..Schedule::default()
        },
    };
    desk.import(&configuration(&source)).await;
    desk.send("/admin/s/objects/publish", "").await;
    let before = desk.public("/v1/search").await.text;

    let moved = async |address: String| {
        let proof = desk.proof().await;
        let body = format!(
            "--cut\r\nContent-Disposition: form-data; name=\"proof\"\r\n\r\n{proof}\r\n\
             --cut\r\nContent-Disposition: form-data; name=\"instead\"\r\n\r\nobjects\r\n\
             --cut\r\nContent-Disposition: form-data; name=\"typed\"\r\n\r\n{address}\r\n--cut--\r\n"
        );
        let request = Request::post("/admin/new")
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=cut")
            .body(Body::from(body))
            .unwrap();
        let to = ask(&desk.private, request).await.to;
        assert_eq!(to, "/admin/s/objects");
        desk.page(&to).await;
        desk.send("/admin/s/objects/internal", "").await;
        desk.send("/admin/s/objects/fields", "field=titles").await;
        desk.send("/admin/s/objects/allowed", "allowed=yes").await.1
    };
    // Others stand under other numbers there.
    let page = moved(format!("{}oai", serve(postcards).await)).await;
    assert!(page.contains("change public addresses"), "{page}");
    assert_eq!(desk.public("/v1/search").await.text, before);
    desk.send("/admin/s/objects/drop", "").await;

    let page = moved(format!("{}oai", serve(letters).await)).await;
    assert!(page.contains("keep their public addresses"), "{page}");
    let (at, page) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/done", "{page}");
    assert_eq!(desk.total().await, 3);
    let kept: Value = desk
        .admin
        .store()
        .state_get("source", "objects")
        .unwrap()
        .unwrap();
    assert_eq!(kept["source"]["name"], json!("Our letters"));
    assert_eq!(kept["source"]["schedule"]["shown_for_days"], json!(7));
    assert_eq!(kept["source"]["policy"]["fields"], json!(["titles"]));
}

static TIED_ANEW: AtomicBool = AtomicBool::new(false);

/// A museum on CollectiveAccess, with its own words for people.
async fn collective(uri: Uri, _: HeaderMap) -> Response {
    if uri.path().ends_with("/Auth") {
        return Json(json!({"ok": true, "data": {"login": {"jwt": "token"}}})).into_response();
    }
    let ties = match TIED_ANEW.load(Ordering::Relaxed) {
        true => ["potter", "giver", "lender"],
        false => ["potter", "giver", "giver"],
    };
    let bundle = |(code, values): (&str, &[&str])| {
        let values: Vec<_> = values.iter().map(|v| json!({"value": v})).collect();
        json!({"code": code, "values": values})
    };
    let bundles: [(&str, &[&str]); 9] = [
        ("ca_objects.object_id", &["1"]),
        ("ca_objects.idno", &["INV-1"]),
        ("ca_objects.preferred_labels.name", &["Teapot"]),
        ("ca_objects.access%convertCodesToIdno=0&delimiter=|", &["1"]),
        ("ca_entities.entity_id", &["5", "6", "7"]),
        (
            "ca_entities.preferred_labels.displayname",
            &["Fairlie, Ada", "CANARY giver", "CANARY other"],
        ),
        ("ca_entities.access", &["1", "1", "1"]),
        ("ca_objects_x_entities.entity_id", &["5", "6", "7"]),
        ("ca_objects_x_entities.type_id", &ties),
    ];
    let row = json!({"id": 1, "bundles": bundles.map(bundle)});
    let found = json!({"search": {"count": 1, "result": [row]}});
    Json(json!({"ok": true, "data": found})).into_response()
}

#[tokio::test(flavor = "multi_thread")]
async fn people_tied_by_a_word_of_the_institution_wait_for_its_meaning() {
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    desk.send("/admin/expert", "on=1").await;
    let mut connection = Connection::new(Kind::Collectiveaccess, serve(collective).await);
    connection.credential = Some("objects".to_owned());
    let source = Source {
        key: "objects".to_owned(),
        name: "Objects".to_owned(),
        domain: Domain::Museum,
        connection,
        mapping: None,
        policy: Policy::proposed(Domain::Museum),
        schedule: Schedule::default(),
    };
    desk.import(&configuration(&source)).await;
    let (_, page) = desk.page("/admin/s/objects").await;
    assert!(page.contains("name=\"secret\""), "{page}");
    desk.send("/admin/s/objects/account", "user=silene&secret=secret")
        .await;
    let (_, page) = desk.page("/admin/s/objects/preview").await;
    assert!(page.contains("What part do these people have?"), "{page}");
    assert!(
        page.contains("“potter”") && page.contains("“giver”"),
        "{page}"
    );
    // Neither the button nor the address goes round the question.
    let (at, _) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/people");

    let answer = "word=giver&part=hidden&word=potter&part=author";
    let (at, page) = desk.send("/admin/s/objects/people", answer).await;
    assert_eq!(at, "/admin/s/objects/preview", "{page}");
    desk.send("/admin/s/objects/publish", "").await;
    let public = "/v1/search?q=teapot";
    let shown = async |desk: &Desktop| {
        let text = desk.public(public).await.text;
        assert!(text.contains("Fairlie"), "{text}");
        for word in ["CANARY", "giver", "potter", "lender"] {
            assert!(!text.contains(word), "{text}");
        }
    };
    shown(&desk).await;

    // A word nobody has seen yet, at a later reading.
    TIED_ANEW.store(true, Ordering::Relaxed);
    let (_, page) = desk.send("/admin/s/objects/read", "").await;
    assert!(
        page.contains("“lender”") && !page.contains("“giver”"),
        "{page}"
    );
    shown(&desk).await;
    let (at, page) = desk.send("/admin/s/objects/change", "to=people").await;
    assert_eq!(at, "/admin/s/objects/people");
    assert!(
        page.contains("“lender”") && page.contains("“giver”"),
        "{page}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_catalogue_someone_closed_is_not_opened_by_another_one() {
    let desk = Desktop::new();
    desk.publish(20).await;
    desk.send("/admin/pause", "").await;
    desk.upload("/admin/new", "drawings.csv", &table(10)).await;
    desk.send("/admin/s/drawings/trade", "trade=museum").await;
    desk.send("/admin/s/drawings/columns", COLUMNS).await;
    let (at, page) = desk.send("/admin/s/drawings/fields", FIELDS).await;
    assert_eq!(at, "/admin/s/drawings/preview", "{page}");
    let (at, _) = desk.send("/admin/s/drawings/publish", "").await;
    assert_eq!(at, "/admin/s/drawings/done");
    let status = desk.public("/v1/search").await.status;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    desk.send("/admin/open", "").await;
    assert_eq!(desk.total().await, 27);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_preview_is_of_the_last_file_sent() {
    let desk = Desktop::new();
    desk.publish(40).await;
    let (upload, preview) = ("/admin/s/objects/replace", "/admin/s/objects/preview");
    desk.upload(upload, "new.csv", &table(4)).await;
    desk.send("/admin/s/objects/change", "").await;
    let (_, page) = desk.page(preview).await;
    assert!(page.contains("4 objects"), "{page}");
    desk.upload(upload, "new.csv", &table(3)).await;
    let (_, page) = desk.page(preview).await;
    assert!(page.contains("3 objects"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_what_the_page_shows_is_published() {
    let desk = Desktop::new();
    desk.prepare(20).await;
    let fields = "/admin/s/objects/fields";
    let (at, open) = desk.send(fields, "field=titles&field=identifiers").await;
    assert_eq!(at, "/admin/s/objects/preview");
    // In another tab, or by someone else.
    desk.send(fields, FIELDS).await;
    let (at, page) = desk.press(&open, "/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/preview", "{page}");
    let status = desk.public("/v1/search").await.status;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let (at, _) = desk.press(&page, "/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/done");
    assert_eq!(desk.total().await, 18);
}

#[tokio::test(flavor = "multi_thread")]
async fn agreeing_is_about_the_hidden_records_that_were_shown() {
    let desk = Desktop::new();
    desk.publish(20).await;
    hide(&desk, "1990.3", "").await;
    hide(&desk, "1990.4", "").await;
    let other = |numbers: &[&str]| {
        let change =
            |table: String, n: &&str| table.replace(&format!("1990.{n};"), &format!("A-{n};"));
        numbers.iter().fold(table(20), change)
    };
    let upload = "/admin/s/objects/replace";
    let (_, open) = desk.upload(upload, "new.csv", &other(&["3"])).await;
    assert!(
        open.contains("1990.3") && !open.contains("1990.4"),
        "{open}"
    );
    // Someone else sends another file.
    desk.send("/admin/s/objects/keep", "").await;
    desk.upload(upload, "new.csv", &other(&["3", "4"])).await;
    hide(&desk, "A-3", "").await;
    let (_, page) = desk
        .press(&open, "/admin/s/objects/accept", "looked=yes")
        .await;
    let found = desk.public("/v1/search?q=%22Teapot+4%22").await.text;
    assert!(!found.contains("A-4"), "{found}");
    assert!(page.contains("1990.4"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn another_backup_does_not_answer_what_was_hidden() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy.sqlite");
    desk.admin.store().backup_to(&copy).unwrap();
    hide(&desk, "1990.3", "").await;
    drop((desk.public, desk.private));
    let_go(desk.admin, &desk.data);
    // The store was damaged: which records were hidden is lost.
    admin::restored::compare_damaged(desk.data.path(), None, &copy, false).unwrap();
    std::fs::copy(&copy, desk.data.path().join("silene.sqlite")).unwrap();
    let desk = Desktop::open(desk.data);
    let desk = put_back(desk, &copy, true);
    let status = desk.public("/v1/search").await.status;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let (at, page) = desk.page("/admin").await;
    assert_eq!(at, "/admin/restored");
    assert!(page.contains("no longer knows which records"), "{page}");
}

/// Silene does not start in between.
fn restore_twice(data: &Path, copy: &Path, agreed: bool) {
    let current = data.join("silene.sqlite");
    for _ in 0..2 {
        admin::restored::compare(data, &current, copy, agreed).unwrap();
        std::fs::copy(copy, &current).unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_restored_twice_in_a_row_answers_no_question() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy.sqlite");
    desk.admin.store().backup_to(&copy).unwrap();
    hide(&desk, "1990.3", "").await;
    drop((desk.public, desk.private));
    let_go(desk.admin, &desk.data);
    restore_twice(desk.data.path(), &copy, true);
    assert_eq!(Desktop::open(desk.data).total().await, 17);

    let new = tempfile::tempdir().unwrap();
    restore_twice(new.path(), &copy, false);
    let desk = Desktop::open(new);
    let status = desk.public("/v1/search").await.status;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(desk.page("/admin").await.0, "/admin/restored");
}

/// A desk whose readings can be held back.
fn desk_that_waits() -> (Desktop, Arc<Mutex<Option<u64>>>) {
    let room = Arc::default();
    let desk = Desk {
        free: Arc::clone(&room),
        ..Desk::default()
    };
    (Desktop::with(tempfile::tempdir().unwrap(), desk), room)
}

/// Holds the readings back until what it gives is dropped.
fn hold(room: &Arc<Mutex<Option<u64>>>) -> Sender<()> {
    let room = Arc::clone(room);
    let ((until, dropped), (held, is_held)) = (channel(), channel());
    std::thread::spawn(move || {
        let _room = room.lock().unwrap();
        held.send(()).unwrap();
        dropped.recv().ok();
    });
    is_held.recv().unwrap();
    until
}

/// Does it while a reading waits, and lets the reading go on.
async fn meanwhile<T>(waits: Sender<()>, done: impl Future<Output = T>) -> T {
    let let_go = async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        drop(waits);
    };
    tokio::join!(done, let_go).0
}

impl Desktop {
    /// Asks for something that starts a reading, without waiting for its end.
    async fn start(&self, address: &str, file: Option<&str>) {
        let proof = self.proof().await;
        let request = match file {
            None => sending(address, &format!("proof={proof}")),
            Some(content) => Request::post(address)
                .header(header::CONTENT_TYPE, "multipart/form-data; boundary=cut")
                .body(Body::from(format!(
                    "--cut\r\nContent-Disposition: form-data; name=\"proof\"\r\n\r\n{proof}\r\n\
                     --cut\r\nContent-Disposition: form-data; name=\"file\"; filename=\"n.csv\"\r\n\r\n\
                     {content}\r\n--cut--\r\n"
                )))
                .unwrap(),
        };
        let reply = ask(&self.private, request).await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.text);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_just_sent_is_not_lost_when_the_answers_change() {
    let (desk, room) = desk_that_waits();
    desk.publish(20).await;
    let replace = "/admin/s/objects/replace";
    let waits = hold(&room);
    desk.start(replace, Some(&table(40))).await;
    desk.send("/admin/s/objects/change", "").await;
    let (_, page) = desk
        .send("/admin/s/objects/fields", "field=titles&field=identifiers")
        .await;
    let publish = "/admin/s/objects/publish";
    let body = carried(&page, publish);
    let publish = ask(&desk.private, sending(publish, &body));
    let reply = meanwhile(waits, publish).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.text);
    desk.page("/admin").await;
    assert_eq!(desk.total().await, 36);

    // Whoever stops the reading of a file gives that file up.
    let waits = hold(&room);
    desk.start(replace, Some(&table(50))).await;
    meanwhile(waits, desk.start("/admin/s/objects/stop", None)).await;
    desk.page("/admin").await;
    assert_eq!(desk.again().total().await, 36);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_sent_while_others_are_read_has_its_turn() {
    let (desk, room) = desk_that_waits();
    desk.publish(20).await;
    for other in ["drawings", "maps"] {
        let step = |name: &str| format!("/admin/s/{other}/{name}");
        desk.upload("/admin/new", &format!("{other}.csv"), &table(5))
            .await;
        desk.send(&step("trade"), "trade=museum").await;
        desk.send(&step("columns"), COLUMNS).await;
        desk.send(&step("fields"), FIELDS).await;
        let (at, page) = desk.send(&step("publish"), "").await;
        assert_eq!(at, step("done"), "{page}");
    }
    // One question is open about a file; another file takes its place.
    let replace = "/admin/s/objects/replace";
    let (_, page) = desk.upload(replace, "new.csv", &table(4)).await;
    assert!(page.contains("/admin/s/objects/accept"), "{page}");
    let waits = hold(&room);
    for other in ["drawings", "maps"] {
        desk.start(&format!("/admin/s/{other}/read"), None).await;
    }
    desk.start(replace, Some(&table(40))).await;
    drop(waits);
    for _ in 0..200 {
        if desk.total().await == 46 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(desk.total().await, 46);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_sent_during_a_reading_takes_its_place() {
    let desk = Desktop::new();
    desk.publish(20).await;
    let (first, second) = (table(20_000), table(30));
    let replace = "/admin/s/objects/replace";
    let at_once = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        desk.start(replace, Some(&second)).await;
    };
    tokio::join!(desk.start(replace, Some(&first)), at_once);
    desk.page("/admin").await;
    assert_eq!(desk.total().await, 27);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_source_that_is_no_longer_read_in_part_is_told() {
    let (address, _) = index().await;
    let desk = Desktop::new();
    desk.send("/admin/language", "language=en").await;
    desk.send("/admin/expert", "on=1").await;
    let whole = index_source(&address, false, &[Field::Titles]);
    let sets = form_urlencoded("sets = ");
    let part = form_urlencoded("query = \"status:open\"\n") + &sets;
    desk.import(&whole.replace(&sets, &part)).await;
    let (at, page) = desk.send("/admin/s/objects/publish", "").await;
    assert_eq!(at, "/admin/s/objects/done", "{page}");
    desk.import(&whole).await;
    let (_, page) = desk.page("/admin/s/objects/preview").await;
    assert!(page.contains("only part of the source"), "{page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_named_after_a_file_is_hidden_under_its_exact_name() {
    let desk = Desktop::new();
    desk.publish(20).await;
    // As a folder of photographs may give.
    let name = " IMG 1.jpg";
    let record = Record {
        id: name.to_owned(),
        ..Record::default()
    };
    let store = desk.admin.store();
    let mut reading = store.begin("objects", Mode::Full, 1).unwrap();
    let today = Context {
        today: Point::year(2026),
    };
    let record = SourceRecord::new(record, Visibility::Public);
    let record = Policy::default().apply(record, &today).published();
    reading.put(&record.unwrap()).unwrap();
    reading.commit(None, true).unwrap();
    let id = silene_store::public_id("objects", name);
    assert!(store.get(&id).unwrap().is_some());
    hide(&desk, &format!("https://x.example/records/{id}"), "").await;
    assert_eq!(store.get(&id).unwrap(), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_old_page_of_accesses_does_not_undo_what_was_just_set() {
    let desk = Desktop::new();
    desk.publish(20).await;
    desk.send("/admin/expert", "on=1").await;
    let access = "/admin/expert/access";
    let form = "site=Museum&per_minute=600&format=csv";
    let old = format!(
        "proof={}&{}&{form}",
        desk.proof().await,
        desk.shown(access).await
    );
    // Meanwhile, another tab keeps the catalogue for those who have a key.
    desk.send(access, &format!("{form}&keys_only=1")).await;
    let reply = ask(&desk.private, sending(access, &old)).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.text);
    assert!(reply.text.contains("were changed since"), "{}", reply.text);
    let (_, page) = desk.page(access).await;
    assert!(
        page.contains("name=\"keys_only\" value=\"1\" checked"),
        "{page}"
    );
    // A key added meanwhile changes none of them.
    let form = format!(
        "proof={}&{}&{form}",
        desk.proof().await,
        desk.shown(access).await
    );
    let key = format!("proof={}&name=Portal&per_minute=60", desk.proof().await);
    let reply = ask(&desk.private, sending("/admin/expert/key", &key)).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    let reply_of_key = reply.text;
    let reply = ask(&desk.private, sending(access, &form)).await;
    assert_eq!(reply.status, StatusCode::SEE_OTHER, "{}", reply.text);

    // The use made of it is told, and what a refused key asked is not of it.
    let (_, key) = reply_of_key.split_once("<code>").unwrap();
    let (key, _) = key.split_once("</code>").unwrap();
    for (key, times) in [(key, 3), ("unknown", 2)] {
        for _ in 0..times {
            let mut request = asking("/v1/search");
            request
                .headers_mut()
                .insert("x-api-key", key.parse().unwrap());
            ask(&desk.public, request).await;
        }
    }
    let (_, page) = desk.page(access).await;
    assert!(page.contains("<td>60</td><td>3</td><td>"), "{page}");
    assert!(!page.contains("<td>–</td>"), "{page}");
    let (_, page) = desk.page("/admin/maintenance").await;
    assert!(page.contains("<td>0</td><td>2</td></tr>"), "{page}");
}
