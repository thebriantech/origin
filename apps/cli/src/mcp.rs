//! Local, read-only MCP over newline-delimited JSON-RPC. The client never supplies a path.
use anyhow::{Context, Result, ensure};
use origin_index::{catalog::Filter, sampling, visual};
use origin_vision::{MODEL, Text};
use serde_json::{Value, json};
use std::{
    io::{BufRead, Read, Write},
    path::Path,
};

fn tools() -> Value {
    let id = json!({"type":"integer","minimum":1});
    let q = json!({"type":"string","minLength":1,"maxLength":512});
    let limit = json!({"type":"integer","minimum":1,"maximum":25});
    let specs = [
        (
            "library_status",
            "Counts and availability for registered sources",
            json!({}),
            json!([]),
        ),
        (
            "search_media",
            "Find files by path fragment and filters such as kind:video min:5 height:1080",
            json!({"query":q,"limit":limit}),
            json!(["query"]),
        ),
        (
            "search_words",
            "Find an OCR or spoken phrase. Prefix with ~ for semantic search",
            json!({"query":q,"limit":limit}),
            json!(["query"]),
        ),
        (
            "search_sounds",
            "Rank sound windows by a description",
            json!({"query":q,"limit":limit}),
            json!(["query"]),
        ),
        (
            "search_scenes",
            "Rank indexed images and video frames from a description",
            json!({"query":q,"limit":limit}),
            json!(["query"]),
        ),
        (
            "search_similar",
            "Find similar media by registered asset ID and optional sample ID",
            json!({"asset_id":id,"sample_id":id,"limit":limit}),
            json!(["asset_id"]),
        ),
        (
            "get_media_metadata",
            "Read metadata for a ready catalog item",
            json!({"asset_id":id}),
            json!(["asset_id"]),
        ),
        (
            "get_video_segments",
            "List sampled frame timestamps for a video",
            json!({"asset_id":id,"limit":limit,"after_ms":{"type":"integer","minimum":0}}),
            json!(["asset_id"]),
        ),
        (
            "get_preview",
            "Return a cached video thumbnail by sample ID",
            json!({"sample_id":id}),
            json!(["sample_id"]),
        ),
    ];
    json!({"tools":specs.map(|(name,description,properties,required)|json!({
        "name":name,"description":description,"annotations":{"readOnlyHint":true},
        "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}
    }))})
}

struct Server<'a> {
    db: &'a Path,
    model: Option<&'a Path>,
    text: Option<Text>,
    phase: u8,
}

fn item(row: &Value) -> Value {
    json!({"asset_id":row["asset_id"],"root_id":row["root_id"],"name":row["relative_path"],
        "bytes":row["bytes"],"metadata":row["metadata"]})
}

impl Server<'_> {
    fn call(&mut self, name: &str, args: &Value) -> Result<Value> {
        let specs = tools();
        let spec = &specs["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .context("unknown tool")?["inputSchema"];
        for key in spec["required"].as_array().unwrap() {
            ensure!(
                args.get(key.as_str().unwrap()).is_some(),
                "missing argument {key}"
            );
        }
        for (k, v) in args.as_object().context("expected object")? {
            ensure!(!spec["properties"][k].is_null(), "unexpected argument {k}");
            match k.as_str() {
                "query" => ensure!(
                    v.as_str()
                        .is_some_and(|s| !s.trim().is_empty() && s.chars().count() <= 512),
                    "invalid query"
                ),
                "limit" => ensure!(
                    v.as_u64().is_some_and(|n| (1..=25).contains(&n)),
                    "invalid limit"
                ),
                _ => ensure!(
                    v.as_i64().is_some_and(|n| n >= i64::from(k != "after_ms")),
                    "invalid identifier or time"
                ),
            }
        }
        let limit = args["limit"].as_u64().unwrap_or(10) as usize;
        let query = args["query"].as_str().unwrap_or("");
        let asset = args["asset_id"].as_i64();
        let mut rows = Vec::new();
        match name {
            "library_status" => origin_index::status(self.db, |mut r| {
                r.as_object_mut().unwrap().remove("root");
                if rows.len() < 100 {
                    rows.push(r);
                }
                Ok(())
            })?,
            "search_media" | "get_media_metadata" => {
                let filter = Filter::parse(query)?;
                origin_index::list(self.db, false, |r| {
                    if rows.len() < limit
                        && asset.is_none_or(|id| r["asset_id"] == id)
                        && filter.matches(&r)
                    {
                        rows.push(item(&r));
                    }
                    Ok(())
                })?;
                ensure!(
                    asset.is_none() || !rows.is_empty(),
                    "unknown or unavailable asset"
                );
            }
            "get_video_segments" => sampling::list(self.db, asset, |r| {
                if rows.len() < limit
                    && args["after_ms"]
                        .as_u64()
                        .is_none_or(|t| r["at_ms"].as_u64().is_some_and(|ms| ms > t))
                {
                    rows.push(json!({"sample_id":r["sample_id"],"at_ms":r["at_ms"],"cached":r["thumbnail_bytes"].as_u64().unwrap_or(0)>0}));
                }
                Ok(())
            })?,
            "get_preview" => {
                let jpeg = sampling::thumbnail(
                    self.db,
                    args["sample_id"].as_i64().context("missing sample")?,
                )?;
                ensure!(jpeg.len() <= 512 * 1024, "preview too large");
                return Ok(
                    json!({"content":[{"type":"image","mimeType":"image/jpeg","data":base64::encode(jpeg)}]}),
                );
            }
            "search_words" => {
                for h in origin_index::words::search(
                    self.db,
                    query,
                    limit,
                    origin_vision::language::MODEL,
                    origin_vision::language::lazy(),
                )? {
                    rows.push(json!({"asset_id":h.asset_id,"at_ms":h.at_ms,"source":h.source,"text":h.text,"score":h.score}));
                }
            }
            "search_sounds" => {
                let dir = std::env::var_os("ORIGIN_CLAP_DIR")
                    .map(std::path::PathBuf::from)
                    .or_else(|| self.model?.parent().map(|p| p.join("clap")))
                    .context("configure ORIGIN_CLAP_DIR")?;
                let v = origin_vision::clap::text(&dir, query)
                    .map_err(|_| anyhow::anyhow!("unable to encode sound query"))?;
                for h in
                    origin_index::sounds::search(self.db, origin_vision::clap::MODEL, &v, limit)?
                {
                    rows.push(json!({"asset_id":h.asset_id,"at_ms":h.at_ms,"score":h.score,"locations":h.locations}));
                }
            }
            "search_scenes" | "search_similar" => {
                let vector = if let Some(id) = asset {
                    visual::reference(self.db, MODEL, id, args["sample_id"].as_i64())?
                } else {
                    if self.text.is_none() {
                        self.text = Some(
                            Text::load(self.model.context("configure a model directory")?)
                                .map_err(|_| anyhow::anyhow!("cannot load local model"))?,
                        );
                    }
                    self.text.as_mut().unwrap().query(query)?
                };
                for hit in visual::search(
                    self.db,
                    MODEL,
                    &vector,
                    limit + usize::from(asset.is_some()),
                )? {
                    if Some(hit.asset_id) != asset && rows.len() < limit {
                        rows.push(json!({"asset_id":hit.asset_id,"root_id":hit.root_id,"at_ms":hit.at_ms,"sample_id":hit.sample_id,"score":hit.score}));
                    }
                }
            }
            _ => anyhow::bail!("unknown tool"),
        }
        let text = serde_json::to_string(&rows)?;
        ensure!(text.len() <= 128 * 1024, "reduce the result limit");
        Ok(json!({"content":[{"type":"text","text":text}]}))
    }

    fn respond(&mut self, req: Value) -> Option<Value> {
        let id = &req["id"];
        let err = |code: i32, message: &str| {
            Some(json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}}))
        };
        if req["jsonrpc"] != "2.0"
            || !req["method"].is_string()
            || (req.get("id").is_some() && !(id.is_string() || id.is_i64()))
        {
            return err(-32600, "Invalid request");
        }
        if req.get("id").is_none() {
            if req["method"] == "notifications/initialized" && self.phase == 1 {
                self.phase = 2;
            }
            return None;
        }
        let params = &req["params"];
        let result = match req["method"].as_str()? {
            "initialize" if self.phase == 0 => {
                if !params["protocolVersion"].is_string() {
                    return err(-32602, "Missing protocolVersion");
                }
                self.phase = 1;
                json!({"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"origin","version":"dev"}})
            }
            "ping" => json!({}),
            _ if self.phase != 2 => return err(-32002, "Not initialized"),
            "tools/list" => tools(),
            "tools/call" => {
                let Some(name) = params["name"].as_str() else {
                    return err(-32602, "Missing tool name");
                };
                if !tools()["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|t| t["name"] == name)
                {
                    return err(-32602, "Unknown tool");
                }
                self.call(name,params.get("arguments").unwrap_or(&json!({}))).unwrap_or_else(|e|json!({"isError":true,"content":[{"type":"text","text":e.to_string()}]}))
            }
            _ => return err(-32601, "Method not found"),
        };
        Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
    }
}

pub fn serve(
    db: &Path,
    model: Option<&Path>,
    mut input: impl BufRead,
    mut out: impl Write,
) -> Result<()> {
    ensure!(db.is_file(), "choose an indexed catalog with --db");
    let mut server = Server {
        db,
        model,
        text: None,
        phase: 0,
    };
    let mut buf = Vec::new();
    loop {
        buf.clear();
        if input.by_ref().take(65537).read_until(b'\n', &mut buf)? == 0 {
            break;
        }
        ensure!(buf.len() <= 65536, "request too large");
        let reply = match serde_json::from_slice(&buf) {
            Ok(req) => server.respond(req),
            Err(_) => Some(
                json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}}),
            ),
        };
        if let Some(value) = reply {
            writeln!(out, "{value}")?;
            out.flush()?;
        }
    }
    Ok(())
}

#[test]
fn read_only_session() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("db.sqlite");
    origin_index::index(dir.path(), &db, 1, false, |_| {})?;
    let input = r#"{"jsonrpc":"2.0","id":0,"method":"tools/list"}
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}
{"jsonrpc":"2.0","method":"notifications/initialized"}
{"jsonrpc":"2.0","id":2,"method":"tools/list"}
{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"library_status"}}
{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"get_preview","arguments":{"sample_id":1,"path":"file.png"}}}
{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"search_media","arguments":{"query":"abc","limit":500}}}
{"jsonrpc":"2.0","id":6,"method":"tools/call","params":{"name":"delete"}}
"#;
    let mut out = Vec::new();
    serve(&db, None, input.as_bytes(), &mut out)?;
    let rows: Vec<Value> = String::from_utf8(out)?
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(rows.len(), 7);
    assert_eq!(rows[0]["error"]["code"], -32002);
    assert!(rows[2]["result"]["tools"].as_array().unwrap().len() >= 9);
    assert!(
        rows[3]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("online")
    );
    assert_eq!(rows[4]["result"]["isError"], true);
    assert_eq!(rows[5]["result"]["isError"], true);
    assert_eq!(rows[6]["error"]["code"], -32602);
    Ok(())
}
