//! The part of the AWF808 Cloud interface that this client uses.
//!
//! The service checks every permission again for each request. Nothing here
//! decides what a person may do.

use anyhow::{Context, Result, bail, ensure};
use reqwest::{Method, StatusCode, Url, header};
use serde::Deserialize;
use serde_json::Value;
use std::{fmt, time::Duration};

pub const SERVER: &str = "https://app.awf808.com";
const VERSION: &str = "1.0";

/// Why the service refused a request.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Refusal {
    pub reason: String,
    pub detail: String,
    pub remedy: Option<String>,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&plain(&self.detail))?;
        match &self.remedy {
            Some(remedy) => write!(f, "\n{}", plain(remedy)),
            None => Ok(()),
        }
    }
}

impl std::error::Error for Refusal {}

/// Text from the service, without anything that a terminal would obey.
pub fn plain(text: &str) -> String {
    text.chars().map(|c| if c.is_control() && c != '\n' && c != '\t' { '\u{fffd}' } else { c }).collect()
}

pub struct Client {
    http: reqwest::Client,
    base: String,
    token: Option<String>,
}

/// Accepts HTTPS, and plain HTTP only on this computer.
pub fn server(text: &str) -> Result<String> {
    let url = Url::parse(text).with_context(|| format!("{text} is not an address"))?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    ensure!(url.scheme() == "https" || (url.scheme() == "http" && local), "Use an https address");
    ensure!(
        url.path() == "/" && url.query().is_none() && url.fragment().is_none() && url.username().is_empty(),
        "Give the address without a path or a user"
    );
    Ok(url.origin().ascii_serialization())
}

impl Client {
    pub fn new(base: &str, token: Option<String>) -> Result<Client> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("awf/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            // A credential never follows a redirect.
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Client { http, base: base.to_owned(), token })
    }

    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        let request = self.http.request(method, format!("{}{path}", self.base)).header("api-version", VERSION);
        match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    pub async fn get(&self, path: &str) -> Result<Value> {
        read(self.request(Method::GET, path).send().await).await
    }

    /// Sends one change. The service recognizes a repetition by its identity,
    /// so a lost answer is asked for again without doing the work twice. It
    /// refuses a body where the change has none, so `None` sends none.
    pub async fn post(&self, path: &str, body: Option<&Value>) -> Result<Value> {
        self.identified(path, body, &uuid::Uuid::now_v7().to_string()).await
    }

    pub async fn identified(&self, path: &str, body: Option<&Value>, id: &str) -> Result<Value> {
        let mut tries = 0;
        loop {
            let mut request = self.request(Method::POST, path).header("awf-request-id", id);
            if let Some(body) = body {
                request = request.json(body);
            }
            match request.send().await {
                Err(e) if tries < 2 && !e.is_builder() => tries += 1,
                other => return read(other).await,
            }
            tokio::time::sleep(Duration::from_millis(500 << tries)).await;
        }
    }

    /// Opens a file without reading it whole.
    pub async fn open(&self, path: &str) -> Result<reqwest::Response> {
        let answer = self.request(Method::GET, path).timeout(Duration::from_secs(600)).send().await;
        checked(answer).await
    }
}

async fn checked(answer: reqwest::Result<reqwest::Response>) -> Result<reqwest::Response> {
    let answer = answer.context("Could not reach AWF808 Cloud. Check the connection and try again")?;
    let status = answer.status();
    if status.is_success() {
        return Ok(answer);
    }
    let json = answer.headers().get(header::CONTENT_TYPE).is_some_and(|t| t.to_str().is_ok_and(|t| t.contains("json")));
    let refusal: Refusal = if json { answer.json().await.unwrap_or_default() } else { Refusal::default() };
    if status == StatusCode::UNAUTHORIZED {
        bail!("You are not signed in any more. Run `awf login`");
    }
    if refusal.detail.is_empty() {
        bail!("AWF808 Cloud answered {status}. Try again later, or update this program");
    }
    Err(refusal.into())
}

async fn read(answer: reqwest::Result<reqwest::Response>) -> Result<Value> {
    let answer = checked(answer).await?;
    if answer.status() == StatusCode::NO_CONTENT {
        return Ok(Value::Null);
    }
    answer.json().await.context("The answer was not readable. Update this program")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_credential_only_travels_over_a_safe_address() {
        assert_eq!(server("https://app.awf808.com/").unwrap(), SERVER);
        assert_eq!(server("http://127.0.0.1:8080").unwrap(), "http://127.0.0.1:8080");
        for bad in ["http://app.awf808.com", "https://a@localhost", "https://app.awf808.com/v1", "ftp://x", "app"] {
            assert!(server(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_title_cannot_control_the_terminal() {
        assert_eq!(plain("a\u{1b}[2Jb\r\nc"), "a\u{fffd}[2Jb\u{fffd}\nc");
    }
}
