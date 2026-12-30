use super::*;
use std::io::Write;

#[derive(clap::Args)]
pub struct Args {
    /// One or more result directories from index or search.
    #[arg(required = true)]
    runs: Vec<PathBuf>,
    /// New standalone HTML file.
    #[arg(long)]
    out: PathBuf,
    /// Use Vietnamese labels.
    #[arg(long)]
    vi: bool,
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn n(v: &Value) -> Result<u64> {
    v.as_u64().context("missing count")
}
fn time(v: &Value) -> Result<f64> {
    v.as_f64().filter(|x| *x >= 0.).context("missing timing")
}
fn elapsed(ms: f64) -> String {
    if ms < 1000. {
        format!("{ms:.2} ms")
    } else {
        format!("{:.2} s", ms / 1000.)
    }
}
fn mib(v: &Value) -> String {
    v.as_u64()
        .map(|b| format!("{:.1} MiB", b as f64 / 1048576.))
        .unwrap_or_else(|| "—".into())
}

fn render(v: &Value, vi: bool, index: usize) -> Result<String> {
    let tr = |en: &'static str, local: &'static str| if vi { local } else { en };
    ensure!(v["schema"] == 1, "unknown benchmark schema");
    let host = &v["host"];
    let mut html = format!(
        "<section><small>#{index:02} · {} / {} · {} {} · {} {}</small>",
        escape(host["os"].as_str().unwrap_or("?")),
        escape(host["arch"].as_str().unwrap_or("?")),
        n(&v["workers"])?,
        tr("workers", "luồng"),
        mib(&host["peak_process_rss_bytes"]),
        tr("peak RSS", "RAM đỉnh")
    );
    if host["debug_assertions"] == true {
        html.push_str("<b> · DEBUG</b>");
    }
    match v["mode"].as_str() {
        Some("real-index" | "generated-index") => {
            let passes = v["passes"].as_array().context("missing passes")?;
            ensure!(!passes.is_empty(), "no passes");
            let first = &passes[0];
            let ready = first["ready"].as_object().context("no inventory")?;
            let mut bytes = 0u64;
            for group in ready.values() {
                bytes = bytes
                    .checked_add(n(&group["bytes"])?)
                    .context("invalid size")?;
            }
            html += &format!(
                "<h2>{} · {} {} · {}</h2><p>{} {} &nbsp; {} {} &nbsp; {} {} · {:.1} {} · {} {}</p>",
                if v["mode"] == "generated-index" {
                    tr("Indexing generated clips", "Lập chỉ mục video tạo thử")
                } else {
                    tr("Real indexing", "Lập chỉ mục thật")
                },
                n(&first["catalog"]["counts"]["discovered"])?,
                tr("files", "tệp"),
                if bytes >= 1073741824 {
                    format!("{:.2} GiB", bytes as f64 / 1073741824.)
                } else {
                    format!("{:.2} MiB", bytes as f64 / 1048576.)
                },
                first["ready"]["image"]["files"].as_u64().unwrap_or(0),
                tr("images", "ảnh"),
                first["ready"]["audio"]["files"].as_u64().unwrap_or(0),
                tr("audio files", "âm thanh"),
                first["ready"]["video"]["files"].as_u64().unwrap_or(0),
                "video",
                first["ready"]["video"]["duration_ms"]
                    .as_f64()
                    .unwrap_or(0.)
                    / 60000.,
                tr("video minutes", "phút video"),
                tr("database", "dung lượng chỉ mục"),
                mib(&passes.last().unwrap()["database_bytes"])
            );
            let stages = [
                ("catalog", tr("Catalog", "Quét và băm")),
                ("posters", tr("Posters", "Ảnh đầu")),
                ("overview", tr("Visual AI", "AI ảnh")),
                ("sound", tr("Audio AI", "AI âm thanh")),
                ("sampling", tr("Sampling", "Lấy mẫu")),
                ("scenes", tr("Scene AI", "AI cảnh")),
            ];
            html += &format!(
                "<div class='table'><table><tr><th>{}</th>",
                tr("Pass", "Lượt")
            );
            let active = stages
                .iter()
                .filter(|(key, _)| !first[*key].is_null())
                .collect::<Vec<_>>();
            for (_, name) in &active {
                html += &format!("<th>{name}</th>");
            }
            html += &format!(
                "<th>{}</th><th>{}</th><th>{}</th></tr>",
                tr("Total", "Tổng"),
                tr("Unchanged", "Không đổi"),
                tr("Errors", "Lỗi")
            );
            for p in passes {
                html += &format!("<tr><td>{}</td>", n(&p["pass"])?);
                for (key, _) in &active {
                    html += &format!("<td>{}</td>", elapsed(time(&p[*key]["elapsed_ms"])?));
                }
                html += &format!(
                    "<td><b>{}</b></td><td>{}</td><td>{}</td></tr>",
                    elapsed(time(&p["total_ms"])?),
                    n(&p["catalog"]["counts"]["skipped"])?,
                    n(&p["stage_failures"])?
                );
            }
            html += "</table></div><div class='bar'>";
            for (i, (key, _)) in active.iter().enumerate() {
                let share = time(&first[*key]["elapsed_ms"])?
                    / time(&first["total_ms"])?.max(0.0001)
                    * 100.;
                html += &format!("<i class='c{i}' style='width:{share:.3}%'></i>");
            }
            html += "</div><p>";
            for (i, (key, name)) in active.iter().enumerate() {
                let share = time(&first[*key]["elapsed_ms"])?
                    / time(&first["total_ms"])?.max(0.0001)
                    * 100.;
                html += &format!("<span><i class='c{i}'></i>{name} {share:.1}%</span>");
            }
            html += "</p>";
        }
        Some("synthetic-search") => {
            let kind = match v["kind"].as_str() {
                Some("name") => tr("Filename filter", "Lọc tên tệp"),
                Some("vector") => tr("Vector search", "Tìm vector"),
                _ => anyhow::bail!("unknown query type"),
            };
            html += &format!(
                "<h2>{kind} · {} {}</h2><p>{} {} · {} {} · {} {}</p>",
                n(&v["assets"])?,
                tr("synthetic files", "tệp mô phỏng"),
                n(&v["vectors"])?,
                tr("vectors", "vector"),
                n(&v["verified"])?,
                tr("verified lookups", "truy vấn đúng"),
                n(&v["warmup"])?,
                tr("warm-up requests", "lượt làm nóng")
            );
            if let Some(ms) = v["warmup_ms"].get(0) {
                html += &format!(
                    "<p>{} <b>{}</b></p>",
                    tr(
                        "First warm-up including cache setup",
                        "Lượt đầu gồm thời gian tạo bộ nhớ đệm"
                    ),
                    elapsed(time(ms)?)
                );
            }
            html += "<div class='stats'>";
            for k in ["p50", "p95", "p99"] {
                html += &format!(
                    "<div>{}<strong>{}</strong></div>",
                    k.to_uppercase(),
                    elapsed(time(&v["latency_ms"][k])?)
                );
            }
            html += &format!(
                "<div>QPS<strong>{:.2}</strong></div></div>",
                time(&v["qps"])?
            );
            if n(&v["queries"])? < 100 {
                html += &format!(
                    "<p>{}</p>",
                    tr(
                        "Fewer than 100 samples. P99 is the maximum observed.",
                        "Dưới 100 mẫu. P99 bằng thời gian cao nhất quan sát được."
                    )
                );
            }
        }
        _ => anyhow::bail!("expected an index or search result"),
    }
    html += "</section>";
    Ok(html)
}

pub fn run(args: Args) -> Result<()> {
    let mut html = String::from(include_str!("report.html"));
    let (lang, title, note) = if args.vi {
        (
            "vi",
            "Đo hiệu năng Origin",
            "Lượt đầu tạo chỉ mục mới. Các lượt sau dùng lại dữ liệu đã xử lý. Màu trên thanh thể hiện thời gian từng bước ở lượt đầu. Tìm kiếm mô phỏng dùng SQLite của Origin, không đo giải mã, AI hay giao diện. RAM đỉnh chỉ tính tiến trình benchmark.",
        )
    } else {
        (
            "en",
            "Origin performance",
            "Pass one uses a fresh catalog. Later passes reuse the index. Bars show the first pass by stage. Synthetic lookups measure SQLite retrieval and exclude decoding, inference and UI. Peak memory covers the benchmark process only.",
        )
    };
    html = html
        .replace("LANGUAGE", lang)
        .replace("HEADING", title)
        .replace("INTRO", note);
    for (i, dir) in args.runs.iter().enumerate() {
        let paths = [dir.join("index.json"), dir.join("search.json")];
        let valid = paths.iter().filter(|p| p.is_file()).collect::<Vec<_>>();
        ensure!(
            valid.len() == 1,
            "each run must contain one index.json or search.json"
        );
        let data: Value = serde_json::from_slice(&fs::read(valid[0])?)?;
        html += &render(&data, args.vi, i + 1)?;
    }
    html += "</main></body></html>";
    let mut file = fs::File::create_new(args.out)?;
    file.write_all(html.as_bytes())?;
    Ok(())
}

#[test]
fn no_injected_markup() {
    assert_eq!(escape("<script>&"), "&lt;script&gt;&amp;");
    assert!(render(&json!({}), false, 1).is_err());
}
