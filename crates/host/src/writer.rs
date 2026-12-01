use crate::{bounded_json, setting};
use anyhow::{anyhow, bail, ensure, Context, Result};
use reqwest::blocking::Client;
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::{fs, path::Path, path::PathBuf, time::Duration};
use uuid::Uuid;
fn read_candidate(dir: &Path, id: &str) -> Result<Value> {
    ensure!(
        Uuid::parse_str(id)?.to_string() == id,
        "invalid ingestion ID"
    );
    let row = crate::queue::read(dir, id)?;
    crate::queue::validated_candidate(id, &row)
}

pub fn run(id: Option<&str>, release: bool) -> Result<()> {
    let source = Uuid::parse_str(&setting("NOTION_DATA_SOURCE_ID")?)?.to_string();
    let token = setting("NOTION_TOKEN")?;
    let path = PathBuf::from(setting("HOME")?).join(".safe-email/notion-writer");
    crate::store::private(&path)?;
    let db = open_ledger(&path.join("writer.sqlite"))?;
    let notion = Notion {
        client: crate::client(15)?,
        token,
        base: "https://api.notion.com/v1".into(),
    };
    let dir = crate::queue_dir();
    if let Some(id) = id {
        if release {
            read_candidate(&dir, id)?;
            notion.release(&db, &source, id)?;
            println!("{id}: released Notion creation attempt");
            return Ok(());
        }
        return notion.publish(&db, &source, &dir, id);
    }
    println!("Watching the review queue for pending Notion invoices");
    loop {
        if dir.exists() {
            notion.scan(&db, &source, &dir)?;
        }
        std::thread::sleep(Duration::from_secs(15));
    }
}
fn open_ledger(path: &Path) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.busy_timeout(Duration::from_secs(5))?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS create_attempt(source_id TEXT NOT NULL,ingestion_id TEXT NOT NULL,PRIMARY KEY(source_id,ingestion_id)) STRICT")?;
    db.execute_batch("CREATE TABLE IF NOT EXISTS delivered(source_id TEXT NOT NULL,ingestion_id TEXT NOT NULL,PRIMARY KEY(source_id,ingestion_id)) STRICT")?;
    Ok(db)
}
fn release_attempt(db: &Connection, source: &str, id: &str) -> Result<usize> {
    Ok(db.execute(
        "DELETE FROM create_attempt WHERE source_id=? AND ingestion_id=? AND NOT EXISTS
         (SELECT 1 FROM delivered WHERE source_id=?1 AND ingestion_id=?2)",
        params![source, id],
    )?)
}

struct Notion {
    client: Client,
    token: String,
    base: String,
}
impl Notion {
    fn scan(&self, db: &Connection, source: &str, dir: &Path) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let name = entry?.file_name();
            let Some(id) = name.to_str() else { continue };
            if Uuid::parse_str(id).is_ok_and(|uuid| uuid.to_string() == id) {
                if let Err(err) = self.publish(db, source, dir, id) {
                    eprintln!("Notion delivery for {id}: {err}");
                }
            }
        }
        Ok(())
    }
    fn publish(&self, db: &Connection, source: &str, dir: &Path, id: &str) -> Result<()> {
        let done: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM delivered WHERE source_id=? AND ingestion_id=?)",
            params![source, id],
            |r| r.get(0),
        )?;
        if done {
            return Ok(());
        }
        let row = read_candidate(dir, id)?;
        let result = self.deliver(db, source, &row)?;
        db.execute(
            "INSERT OR IGNORE INTO delivered VALUES(?,?)",
            params![source, id],
        )?;
        println!("{id}: {result}");
        Ok(())
    }

    fn request(
        &self,
        path: &str,
        body: Option<&Value>,
    ) -> reqwest::Result<reqwest::blocking::Response> {
        let url = format!("{}{path}", self.base);
        let req = if let Some(body) = body {
            self.client.post(url).json(body)
        } else {
            self.client.get(url)
        };
        req.bearer_auth(&self.token)
            .header("Notion-Version", "2026-03-11")
            .send()
    }
    fn read(&self, path: &str, body: Option<&Value>) -> Result<Value> {
        let r = self
            .request(path, body)
            .map_err(|_| anyhow!("Notion request failed; check connectivity before retrying"))?;
        ensure!(
            r.status().is_success(),
            "Notion HTTP {}",
            r.status().as_u16()
        );
        bounded_json(r, 2 * 1024 * 1024)
    }
    fn release(&self, db: &Connection, source: &str, id: &str) -> Result<()> {
        ensure!(
            self.find(source, id)?.is_none(),
            "Notion row already exists; resume the writer to reconcile it"
        );
        ensure!(
            release_attempt(db, source, id)? == 1,
            "no creation attempt to release"
        );
        Ok(())
    }
    fn find(&self, source: &str, id: &str) -> Result<Option<Value>> {
        let path = format!("/data_sources/{source}");
        let query = json!({
            "filter": {"property":"Ingestion ID", "rich_text":{"equals":id}},
            "page_size": 2
        });
        let found = self.read(&format!("{path}/query"), Some(&query))?;
        let rows = found["results"]
            .as_array()
            .context("invalid Notion response")?;
        ensure!(
            found["has_more"] == false && rows.len() <= 1,
            "duplicate or incomplete Notion query"
        );
        Ok(rows.first().cloned())
    }
    fn deliver(&self, db: &Connection, source: &str, row: &Value) -> Result<&'static str> {
        let id = row["ingestionId"]
            .as_str()
            .context("missing ingestion ID")?;
        let c = &row["candidate"];
        let amount = c["minorUnits"]
            .as_str()
            .context("missing amount")?
            .parse::<u64>()?;
        let fields = [
            ("Ingestion ID", &row["ingestionId"]),
            ("Supplier", &c["supplier"]),
            ("Currency", &c["currency"]),
            ("Minor Units", &c["minorUnits"]),
            ("Classification", &row["classification"]),
        ];
        let path = format!("/data_sources/{source}");
        if let Some(existing) = self.find(source, id)? {
            let props = &existing["properties"];
            for (name, expected) in fields {
                let matches = if name == "Minor Units" && props[name]["number"].is_number() {
                    amount <= 9007199254740991
                        && props[name]["number"].as_f64() == Some(amount as f64)
                } else {
                    let parts = props[name]["rich_text"]
                        .as_array()
                        .context("invalid existing Notion property")?;
                    let mut value = String::new();
                    for part in parts {
                        value.push_str(
                            part["plain_text"]
                                .as_str()
                                .context("invalid text property")?,
                        );
                    }
                    expected == &value
                };
                ensure!(
                    matches,
                    "existing Notion candidate differs; resolve manually"
                );
            }
            ensure!(
                matches!(
                    props["Review Status"]["select"]["name"].as_str(),
                    Some("Pending" | "Verified" | "Rejected")
                ),
                "existing row requires manual review"
            );
            return Ok("Reused existing Notion candidate");
        }
        let schema = self.read(&path, None)?;
        let text = |s: &Value| json!([{"type":"text","text":{"content":s}}]);
        let mut props = json!({});
        for (name, value) in fields {
            props[name] = json!({"rich_text":text(value)})
        }
        match schema["properties"]["Minor Units"]["type"].as_str() {
            Some("rich_text") => (),
            Some("number") if amount <= 9007199254740991 => {
                props["Minor Units"] = json!({"number":amount})
            }
            _ => bail!("use a Text property for Minor Units to preserve this amount exactly"),
        }
        props["Name"] = json!({"title":text(&json!(format!("Invoice candidate {}",c["supplier"].as_str().unwrap_or_default())))});
        props["Review Status"] = json!({"select":{"name":"Pending"}});
        let page = json!({
            "parent":{"type":"data_source_id","data_source_id":source},
            "properties":props
        });
        self.create(db, source, id, &page)
    }

    fn create(
        &self,
        db: &Connection,
        source: &str,
        id: &str,
        page: &Value,
    ) -> Result<&'static str> {
        ensure!(
            db.execute(
                "INSERT OR IGNORE INTO create_attempt VALUES(?,?)",
                params![source, id]
            )? == 1,
            "existing creation attempt; check Notion before retrying"
        );
        let r = match self.request("/pages", Some(page)) {
            Ok(response) => response,
            Err(err) if err.is_connect() => {
                release_attempt(db, source, id)?;
                bail!("Could not connect to Notion; creation will be retried");
            }
            Err(_) => bail!("Notion create outcome uncertain; check database"),
        };
        if matches!(r.status().as_u16(), 400 | 401 | 403 | 404 | 429) {
            release_attempt(db, source, id)?;
            bail!("Notion HTTP {}", r.status().as_u16())
        }
        ensure!(
            r.status().is_success(),
            "Notion create outcome uncertain; check database"
        );
        let created = bounded_json(r, 2 * 1024 * 1024)?;
        ensure!(
            created["object"] == "page" && created["id"].is_string(),
            "unexpected create response; check Notion"
        );
        Ok("Created pending Notion candidate")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row() -> Value {
        json!({"ingestionId":"c62f9be0-0a36-4172-af61-8f88ac000000","candidate":{"supplier":"V01","currency":"USD","minorUnits":"18446744073709551615"},"classification":"invoice","status":"review"})
    }
    fn db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE create_attempt(source_id TEXT,ingestion_id TEXT,PRIMARY KEY(source_id,ingestion_id)); CREATE TABLE delivered(source_id TEXT,ingestion_id TEXT,PRIMARY KEY(source_id,ingestion_id))").unwrap();
        db
    }
    fn create_replies(status: u16) -> Vec<(u16, Value)> {
        vec![
            (200, json!({"results":[],"has_more":false})),
            (
                200,
                json!({"properties":{"Minor Units":{"type":"rich_text"}}}),
            ),
            (status, json!({"object":"page","id":"test"})),
        ]
    }
    #[test]
    fn exact_pending_amount_and_preserved_review_decisions() {
        let (url, worker) = crate::tests::server(create_replies(200));
        let db = db();
        let mut notion = Notion {
            client: crate::client(5).unwrap(),
            base: url,
            token: "test".into(),
        };
        assert!(notion.deliver(&db, "source", &row()).is_ok());
        let requests = worker.join().unwrap();
        let body: Value = serde_json::from_str(&requests[2].1).unwrap();
        let mut props = body["properties"].clone();
        assert_eq!(props["Review Status"]["select"]["name"], "Pending");
        assert_eq!(
            props["Minor Units"]["rich_text"][0]["text"]["content"],
            "18446744073709551615"
        );
        for value in props.as_object_mut().unwrap().values_mut() {
            if let Some(parts) = value["rich_text"].as_array_mut() {
                for p in parts {
                    p["plain_text"] = p["text"]["content"].clone()
                }
            }
        }
        for status in ["Verified", "Pending", "Rejected"] {
            props["Review Status"]["select"]["name"] = json!(status);
            let (url, worker) = crate::tests::server(vec![(
                200,
                json!({"has_more":false,"results":[{"properties":props}]}),
            )]);
            notion.base = url;
            assert!(notion.deliver(&db, "source", &row()).is_ok());
            worker.join().unwrap();
        }
    }
    #[test]
    fn background_scan_delivers_existing_queue_once_across_restarts() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("queue");
        let item = row();
        crate::queue::save(&dir, item["ingestionId"].as_str().unwrap(), &item).unwrap();
        std::fs::write(dir.join(".partial"), "incomplete").unwrap();
        let path = tmp.path().join("writer.sqlite");
        let db = open_ledger(&path).unwrap();
        let (url, worker) = crate::tests::server(create_replies(200));
        let notion = Notion {
            client: crate::client(5).unwrap(),
            base: url,
            token: "test".into(),
        };
        notion.scan(&db, "source", &dir).unwrap();
        assert_eq!(worker.join().unwrap().len(), 3);
        drop(db);
        let db = open_ledger(&path).unwrap();
        assert_eq!(
            db.query_row("SELECT count(*) FROM delivered", [], |r| r.get::<_, u32>(0))
                .unwrap(),
            1
        );
        notion.scan(&db, "source", &dir).unwrap();
    }
    #[test]
    fn manual_release_requires_an_absent_notion_row() {
        let db = db();
        db.execute("INSERT INTO create_attempt VALUES('source','held')", [])
            .unwrap();
        let (url, worker) = crate::tests::server(vec![
            (200, json!({"results":[{}],"has_more":false})),
            (200, json!({"results":[],"has_more":false})),
        ]);
        let notion = Notion {
            client: crate::client(5).unwrap(),
            base: url,
            token: "test".into(),
        };
        assert!(notion.release(&db, "source", "held").is_err());
        notion.release(&db, "source", "held").unwrap();
        assert_eq!(release_attempt(&db, "source", "held").unwrap(), 0);
        worker.join().unwrap();
    }

    #[test]
    fn connect_failure_releases_attempt_for_later_delivery() {
        let (offline, server) = crate::tests::server(vec![]);
        server.join().unwrap();
        let db = db();
        let mut notion = Notion {
            client: crate::client(5).unwrap(),
            base: offline,
            token: "test".into(),
        };
        let item = row();
        let id = item["ingestionId"].as_str().unwrap();
        let err = notion.create(&db, "source", id, &json!({})).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Could not connect to Notion; creation will be retried"
        );

        let (url, server) = crate::tests::server(create_replies(200));
        notion.base = url;
        assert_eq!(
            notion.deliver(&db, "source", &item).unwrap(),
            "Created pending Notion candidate"
        );
        assert_eq!(server.join().unwrap().len(), 3);
    }

    #[test]
    fn uncertain_creates_keep_reservation_definite_rejections_release_it() {
        for (status, count) in [(500, 1), (429, 0)] {
            let (url, worker) = crate::tests::server(create_replies(status));
            let db = db();
            let notion = Notion {
                client: crate::client(5).unwrap(),
                base: url,
                token: "test".into(),
            };
            assert!(notion.deliver(&db, "source", &row()).is_err());
            assert_eq!(
                db.query_row("SELECT count(*) FROM create_attempt", [], |r| r
                    .get::<_, i32>(0))
                    .unwrap(),
                count
            );
            worker.join().unwrap();
        }
    }
    #[test]
    fn duplicate_query_and_missing_pagination_flag_block_creation() {
        for response in [
            json!({"results":[{},{}],"has_more":false}),
            json!({"results":[]}),
            json!({"results":[],"has_more":true}),
        ] {
            let (url, worker) = crate::tests::server(vec![(200, response)]);
            let notion = Notion {
                client: crate::client(5).unwrap(),
                token: "test".into(),
                base: url,
            };
            assert!(notion.deliver(&db(), "source", &row()).is_err());
            assert_eq!(worker.join().unwrap().len(), 1);
        }
    }
    #[test]
    fn legacy_number_property_accepts_only_exact_safe_integers() {
        let mut small = row();
        small["candidate"]["minorUnits"] = json!("1200");
        for (record, ok) in [(small, true), (row(), false)] {
            let mut replies = create_replies(200);
            replies[1].1["properties"]["Minor Units"]["type"] = json!("number");
            if !ok {
                replies.pop();
            }
            let (url, worker) = crate::tests::server(replies);
            let notion = Notion {
                client: crate::client(5).unwrap(),
                token: "test".into(),
                base: url,
            };
            assert_eq!(notion.deliver(&db(), "source", &record).is_ok(), ok);
            let calls = worker.join().unwrap();
            if ok {
                let created: Value = serde_json::from_str(&calls[2].1).unwrap();
                assert_eq!(created["properties"]["Minor Units"]["number"], 1200);
            }
        }
    }
}
