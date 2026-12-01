use crate::{bounded_json, setting};
use anyhow::{anyhow, bail, ensure, Context, Result};
use base64::{
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
    Engine,
};
use reqwest::blocking::{Client, RequestBuilder, Response};
use reqwest::StatusCode;
use serde::Deserialize;
use std::{
    collections::HashSet,
    env,
    time::{Duration, Instant},
};

const RAW_RESPONSE_LIMIT: u64 = 40 * 1024 * 1024;
const MESSAGES: &str = "https://gmail.googleapis.com/gmail/v1/users/me/messages";
#[derive(Debug)]
pub struct InvalidRaw(anyhow::Error);

impl std::fmt::Display for InvalidRaw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for InvalidRaw {}

struct Grant {
    client: String,
    secret: String,
    refresh: String,
}
pub struct Gmail {
    http: Client,
    messages: String,
    oauth: String,
    grant: Option<Grant>,
    token: String,
    renew: Instant,
}
impl Gmail {
    pub fn new() -> Result<Self> {
        let offline = [
            "GMAIL_CLIENT_ID",
            "GMAIL_CLIENT_SECRET",
            "GMAIL_REFRESH_TOKEN",
        ]
        .iter()
        .any(|k| env::var(k).is_ok_and(|s| !s.is_empty()));
        let grant = if offline {
            Some(Grant {
                client: setting("GMAIL_CLIENT_ID")?,
                secret: setting("GMAIL_CLIENT_SECRET")?,
                refresh: setting("GMAIL_REFRESH_TOKEN")?,
            })
        } else {
            None
        };
        Ok(Self {
            http: crate::client(30)?,
            messages: MESSAGES.into(),
            oauth: "https://oauth2.googleapis.com/token".into(),
            token: if offline {
                String::new()
            } else {
                setting("GMAIL_ACCESS_TOKEN")?
            },
            grant,
            renew: Instant::now(),
        })
    }
    #[cfg(test)]
    pub fn simulation(url: &str) -> Self {
        Self {
            http: crate::client(5).unwrap(),
            messages: format!("{url}/messages"),
            oauth: format!("{url}/token"),
            grant: None,
            token: "synthetic".into(),
            renew: Instant::now(),
        }
    }

    fn refresh(&mut self) -> Result<()> {
        let g = self
            .grant
            .as_ref()
            .context("configure offline Gmail authorization")?;
        let res = self
            .http
            .post(&self.oauth)
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", g.client.as_str()),
                ("client_secret", &g.secret),
                ("refresh_token", &g.refresh),
            ])
            .send()
            .map_err(|_| anyhow!("unable to reach Google OAuth"))?;
        let ok = res.status().is_success();
        let data = bounded_json(res, 65536)?;
        ensure!(data["error"]!="invalid_grant","Gmail authorization expired or was revoked. Reauthorize the mailbox and replace GMAIL_REFRESH_TOKEN.");
        ensure!(
            ok,
            "Google OAuth renewal failed; check collector credentials"
        );
        self.token = data["access_token"]
            .as_str()
            .filter(|s| !s.is_empty())
            .context("missing access token")?
            .to_string();
        let secs = data["expires_in"]
            .as_u64()
            .context("missing token expiry")?
            .min(86400);
        self.renew = Instant::now() + Duration::from_secs(secs.saturating_sub(60));
        Ok(())
    }
    fn get(&mut self, make: impl Fn(&Client) -> RequestBuilder) -> Result<Response> {
        if self.grant.is_some() && Instant::now() >= self.renew {
            self.refresh()?;
        }
        let send = |this: &Self| {
            make(&this.http)
                .bearer_auth(&this.token)
                .send()
                .map_err(|_| anyhow!("could not reach Gmail"))
        };
        let mut res = send(self)?;
        if res.status() == StatusCode::UNAUTHORIZED && self.grant.is_some() {
            self.refresh()?;
            res = send(self)?;
        }
        Ok(res)
    }
    pub fn raw(&mut self, id: &str) -> Result<Option<Vec<u8>>> {
        ensure!(valid_id(id), "invalid Gmail message ID");
        let url = format!("{}/{id}", self.messages);
        let res = self.get(|c| {
            c.get(&url)
                .query(&[("format", "raw"), ("fields", "id,raw")])
        })?;
        if res.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if res.status() == StatusCode::PAYLOAD_TOO_LARGE {
            return Err(InvalidRaw(anyhow!("Gmail response exceeds limit")).into());
        }
        ensure!(
            res.status().is_success(),
            "Gmail fetch failed (HTTP {})",
            res.status().as_u16()
        );
        let data = bounded_json(res, RAW_RESPONSE_LIMIT).map_err(|err| {
            if err.is::<std::io::Error>() {
                err
            } else {
                InvalidRaw(err).into()
            }
        })?;
        decode_raw(id, &data)
            .map(Some)
            .map_err(|err| InvalidRaw(err).into())
    }
    pub fn list(&mut self, subjects: &[String], after: i64) -> Result<Vec<String>> {
        let terms = subjects
            .iter()
            .map(|s| format!("subject:\"{s}\""))
            .collect::<Vec<_>>()
            .join(" ");
        let filter = if subjects.len() == 1 {
            terms
        } else {
            format!("{{{terms}}}")
        };
        let query = format!("in:inbox {filter} after:{after}");
        let mut token = String::new();
        let mut pages = HashSet::new();
        let mut ids = vec![];
        let mut seen = HashSet::new();
        let url = self.messages.clone();
        loop {
            let res = self.get(|c| {
                let req = c.get(&url).query(&[
                    ("q", query.as_str()),
                    ("fields", "messages(id),nextPageToken"),
                    ("maxResults", "50"),
                ]);
                if token.is_empty() {
                    req
                } else {
                    req.query(&[("pageToken", &token)])
                }
            })?;
            if res.status() == StatusCode::NO_CONTENT {
                break;
            }
            if !res.status().is_success() {
                let status = res.status();
                let data = bounded_json(res, 65536).unwrap_or_default();
                if data
                    .pointer("/error/details/0/reason")
                    .is_some_and(|s| s == "SERVICE_DISABLED")
                {
                    bail!("enable the Gmail API in the OAuth client's Google Cloud project")
                }
                bail!("Gmail lookup failed (HTTP {})", status.as_u16());
            }
            #[derive(Deserialize)]
            struct Message {
                id: String,
            }
            #[derive(Deserialize)]
            struct Page {
                #[serde(default)]
                messages: Vec<Message>,
                #[serde(default, rename = "nextPageToken")]
                next: String,
            }
            let page: Page = serde_json::from_value(bounded_json(res, 1024 * 1024)?)
                .map_err(|_| anyhow!("invalid Gmail list response"))?;
            for m in page.messages {
                ensure!(valid_id(&m.id), "invalid Gmail message ID");
                if seen.insert(m.id.clone()) {
                    ids.push(m.id)
                }
            }
            token = page.next;
            if token.is_empty() {
                break;
            }
            ensure!(pages.insert(token.clone()), "Gmail repeated a page token");
        }
        Ok(ids)
    }
}
fn decode_raw(id: &str, data: &serde_json::Value) -> Result<Vec<u8>> {
    ensure!(data["id"] == id, "Gmail message ID mismatch");
    let raw = data["raw"].as_str().context("missing raw MIME")?;
    let bytes = URL_SAFE_NO_PAD
        .decode(raw)
        .or_else(|_| URL_SAFE.decode(raw))
        .map_err(|_| anyhow!("invalid Gmail MIME encoding"))?;
    ensure!(!bytes.is_empty(), "empty Gmail message");
    Ok(bytes)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
pub fn subjects(value: &str) -> Result<Vec<String>> {
    let mut out = vec![];
    for s in (if value.trim().is_empty() {
        "Safe Email Local Test"
    } else {
        value
    })
    .split(',')
    .map(str::trim)
    {
        ensure!(
            !s.is_empty() && !s.chars().any(|c| c.is_control() || matches!(c, '"' | '\\')),
            "invalid watch subject"
        );
        if !out.iter().any(|x| x == s) {
            out.push(s.to_string());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn local(url: &str) -> Gmail {
        Gmail {
            http: crate::client(5).unwrap(),
            grant: Some(Grant {
                client: "id".into(),
                secret: "secret".into(),
                refresh: "test".into(),
            }),
            messages: format!("{url}/messages"),
            oauth: format!("{url}/token"),
            token: String::new(),
            renew: Instant::now(),
        }
    }
    #[test]
    fn refresh_retry_pagination_and_raw_lookup() {
        let token = json!({"access_token":"test","expires_in":3600});
        let (url, requests) = crate::tests::server(vec![
            (200, token.clone()),
            (401, json!({})),
            (200, token),
            (200, json!({"messages":[{"id":"a"}],"nextPageToken":"next"})),
            (200, json!({"messages":[{"id":"a"},{"id":"b"}]})),
            (200, json!({"id":"a","raw":"aGk"})),
            (404, json!({})),
        ]);
        let mut gmail = local(&url);
        assert_eq!(
            gmail
                .list(&subjects("invoice, bill,invoice").unwrap(), 100)
                .unwrap(),
            ["a", "b"]
        );
        assert_eq!(gmail.raw("a").unwrap().unwrap(), b"hi");
        assert!(gmail.raw("b").unwrap().is_none());
        let r = requests.join().unwrap();
        assert_eq!(r[0].0, "/token");
        assert!(r[0].1.contains("grant_type=refresh_token"));
        assert_eq!(r[2].0, "/token");
        assert!(r[4].0.contains("pageToken=next"));
        assert!(r[5].0.contains("format=raw"));
    }
    #[test]
    fn rejected_grant_has_safe_actionable_error() {
        let (url, worker) = crate::tests::server(vec![(
            400,
            json!({"error":"invalid_grant","description":"PRIVATE"}),
        )]);
        let err = local(&url).refresh().unwrap_err().to_string();
        assert!(err.contains("Reauthorize"));
        assert!(!err.contains("PRIVATE"));
        worker.join().unwrap();
    }
    #[test]
    fn invalid_ids_and_filter_rejected() {
        for s in ["a,,b", "a\"b", "a\\b", "x\ny"] {
            assert!(subjects(s).is_err());
        }
        assert!(!valid_id("../me"));
        assert!(valid_id("abc_123-456"));
    }
    #[test]
    fn malformed_or_repeated_pages_fail_closed() {
        for replies in [
            vec![(200, json!({"messages":[{"id":"../invalid"}]}))],
            vec![(200, json!({"messages":{}}))],
            vec![
                (200, json!({"nextPageToken":"cycle"})),
                (200, json!({"nextPageToken":"cycle"})),
            ],
        ] {
            let (url, worker) = crate::tests::server(replies);
            assert!(Gmail::simulation(&url)
                .list(&["invoice".into()], 1)
                .is_err());
            worker.join().unwrap();
        }
    }
    #[test]
    fn invalid_mime_and_mismatched_ids_never_reach_the_store() {
        for reply in [
            json!({"id":"a","raw":"aGk!"}),
            json!({"id":"a","raw":""}),
            json!({"id":"b","raw":"aGk"}),
        ] {
            let (url, worker) = crate::tests::server(vec![(200, reply)]);
            assert!(Gmail::simulation(&url).raw("a").is_err());
            worker.join().unwrap();
        }
    }
    #[test]
    fn oversized_raw_response_is_message_specific() {
        use std::io::Read;
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}", server.server_addr());
        let worker = std::thread::spawn(move || {
            let request = server
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap();
            let size = RAW_RESPONSE_LIMIT + 1;
            let body = std::io::repeat(b' ').take(size);
            request
                .respond(tiny_http::Response::new(
                    tiny_http::StatusCode(200),
                    vec![],
                    body,
                    Some(size as usize),
                    None,
                ))
                .unwrap();
        });
        let err = Gmail::simulation(&url).raw("oversized").unwrap_err();
        assert!(err.is::<InvalidRaw>());
        assert_eq!(err.to_string(), "response exceeds limit");
        worker.join().unwrap();
    }

    #[test]
    fn gmail_error_diagnostics_exclude_response_bodies() {
        let (url, worker) =
            crate::tests::server(vec![(403, json!({"error":{"message":"PRIVATE"}}))]);
        assert_eq!(
            Gmail::simulation(&url)
                .list(&["invoice".into()], 1)
                .unwrap_err()
                .to_string(),
            "Gmail lookup failed (HTTP 403)"
        );
        worker.join().unwrap();
    }
}
