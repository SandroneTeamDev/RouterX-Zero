use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LedgerRow {
    #[serde(rename = "t")]
    pub ts: i64,
    #[serde(rename = "reqId", default)]
    pub req_id: String,
    pub prov: String,
    pub model: String,
    pub req: String,
    #[serde(rename = "in", default)]
    pub input: u64,
    #[serde(default)]
    pub out: u64,
    #[serde(default)]
    pub reas: u64,
    #[serde(default)]
    pub cr: u64,
    #[serde(default)]
    pub cw: u64,
    #[serde(default)]
    pub ms: u64,
    #[serde(rename = "ttftMs", default)]
    pub ttft_ms: u64,
    #[serde(default)]
    pub st: u16,
    #[serde(default)]
    pub attempt: u32,
    #[serde(default)]
    pub tries: u32,
    #[serde(rename = "usageSource", default)]
    pub usage_source: String,
    #[serde(rename = "failureKind", default)]
    pub failure_kind: String,
    #[serde(default)]
    pub session: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Summary {
    pub requests: u64,
    pub failures: u64,
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
    #[serde(rename = "cacheRead")]
    pub cache_read: u64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: u64,
    #[serde(rename = "avgMs")]
    pub avg_ms: u64,
    #[serde(rename = "avgTtftMs")]
    pub avg_ttft_ms: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GroupRow {
    pub key: String,
    pub requests: u64,
    pub failures: u64,
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub avg_ms: u64,
    pub avg_ttft_ms: u64,
}

pub fn month_file(dir: &Path, ts: i64) -> PathBuf {
    let dt = chrono::DateTime::from_timestamp(ts, 0)
        .unwrap_or_else(|| chrono::DateTime::from_timestamp(0, 0).unwrap());
    dir.join(format!("ledger-{}.jsonl", dt.format("%Y%m")))
}

pub fn append_row(dir: &Path, row: &LedgerRow) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let path = month_file(dir, row.ts);
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    let line = serde_json::to_string(row).unwrap_or_default();
    writeln!(f, "{line}")?;
    Ok(())
}

pub fn read_rows(dir: &Path) -> std::io::Result<Vec<LedgerRow>> {
    let mut out = Vec::new();
    if !dir.exists() {
        return Ok(out);
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let f = std::fs::File::open(&path)?;
        for line in BufReader::new(f).lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            if let Ok(row) = serde_json::from_str::<LedgerRow>(&line) {
                out.push(row);
            }
        }
    }
    out.sort_by_key(|r| r.ts);
    Ok(out)
}

pub fn filter_range(rows: &[LedgerRow], from: i64, to: i64) -> Vec<LedgerRow> {
    rows.iter()
        .filter(|r| r.ts >= from && r.ts <= to)
        .cloned()
        .collect()
}

pub fn summarize(rows: &[LedgerRow]) -> Summary {
    let mut s = Summary::default();
    let mut ms_total = 0u64;
    let mut ttft_total = 0u64;
    let mut ttft_count = 0u64;
    for r in rows {
        s.requests += 1;
        if r.st >= 400 {
            s.failures += 1;
        }
        s.input += r.input;
        s.output += r.out;
        s.reasoning += r.reas;
        s.cache_read += r.cr;
        s.cache_write += r.cw;
        ms_total += r.ms;
        if r.ttft_ms > 0 {
            ttft_total += r.ttft_ms;
            ttft_count += 1;
        }
    }
    s.avg_ms = ms_total.checked_div(s.requests).unwrap_or(0);
    s.avg_ttft_ms = ttft_total.checked_div(ttft_count).unwrap_or(0);
    s
}

#[derive(Default)]
struct Acc {
    requests: u64,
    failures: u64,
    input: u64,
    output: u64,
    reasoning: u64,
    cache_read: u64,
    cache_write: u64,
    ms: u64,
    ttft: u64,
    ttft_count: u64,
}

fn group_rows<F: Fn(&LedgerRow) -> String>(rows: &[LedgerRow], key: F) -> Vec<GroupRow> {
    let mut map: BTreeMap<String, Acc> = BTreeMap::new();
    for r in rows {
        let e = map.entry(key(r)).or_default();
        e.requests += 1;
        if r.st >= 400 {
            e.failures += 1;
        }
        e.input += r.input;
        e.output += r.out;
        e.reasoning += r.reas;
        e.cache_read += r.cr;
        e.cache_write += r.cw;
        e.ms += r.ms;
        if r.ttft_ms > 0 {
            e.ttft += r.ttft_ms;
            e.ttft_count += 1;
        }
    }
    map.into_iter()
        .map(|(k, v)| GroupRow {
            key: k,
            requests: v.requests,
            failures: v.failures,
            input: v.input,
            output: v.output,
            reasoning: v.reasoning,
            cache_read: v.cache_read,
            cache_write: v.cache_write,
            avg_ms: v.ms.checked_div(v.requests).unwrap_or(0),
            avg_ttft_ms: v.ttft.checked_div(v.ttft_count).unwrap_or(0),
        })
        .collect()
}

pub fn by_provider(rows: &[LedgerRow]) -> Vec<GroupRow> {
    group_rows(rows, |r| r.prov.clone())
}

pub fn by_model(rows: &[LedgerRow]) -> Vec<GroupRow> {
    group_rows(rows, |r| format!("{}/{}", r.prov, r.model))
}

pub fn by_day(rows: &[LedgerRow]) -> Vec<GroupRow> {
    group_rows(rows, |r| {
        chrono::DateTime::from_timestamp(r.ts, 0)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default()
    })
}

pub fn heatmap(rows: &[LedgerRow]) -> Vec<Vec<u64>> {
    let mut grid = vec![vec![0u64; 24]; 7];
    for r in rows {
        if let Some(dt) = chrono::DateTime::from_timestamp(r.ts, 0) {
            use chrono::{Datelike, Timelike};
            let wd = dt.weekday().num_days_from_monday() as usize;
            grid[wd][dt.hour() as usize] += 1;
        }
    }
    grid
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsvKind {
    All,
    Failures,
    Summary,
}

impl CsvKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "all" | "rows" => Some(CsvKind::All),
            "failures" | "fail" => Some(CsvKind::Failures),
            "summary" => Some(CsvKind::Summary),
            _ => None,
        }
    }
}

pub fn csv_escape(s: &str) -> String {
    let safe = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    if safe.contains(',') || safe.contains('"') || safe.contains('\n') {
        format!("\"{}\"", safe.replace('"', "\"\""))
    } else {
        safe
    }
}

const ROW_HEADER: &str = "time,request_id,provider,model,requested,input,output,reasoning,cache_read,cache_write,ttft_ms,ms,status,attempt,tries,usage_source,failure_kind,session";

fn csv_row(r: &LedgerRow) -> String {
    let time = chrono::DateTime::from_timestamp(r.ts, 0)
        .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default();
    [
        csv_escape(&time),
        csv_escape(&r.req_id),
        csv_escape(&r.prov),
        csv_escape(&r.model),
        csv_escape(&r.req),
        r.input.to_string(),
        r.out.to_string(),
        r.reas.to_string(),
        r.cr.to_string(),
        r.cw.to_string(),
        r.ttft_ms.to_string(),
        r.ms.to_string(),
        r.st.to_string(),
        r.attempt.to_string(),
        r.tries.to_string(),
        csv_escape(&r.usage_source),
        csv_escape(&r.failure_kind),
        csv_escape(&r.session),
    ]
    .join(",")
}

pub fn csv_export(rows: &[LedgerRow], kind: CsvKind) -> String {
    let mut out = String::from("\u{feff}");
    match kind {
        CsvKind::All | CsvKind::Failures => {
            out.push_str(ROW_HEADER);
            out.push_str("\r\n");
            for r in rows {
                if kind == CsvKind::Failures && r.st < 400 && r.failure_kind.is_empty() {
                    continue;
                }
                out.push_str(&csv_row(r));
                out.push_str("\r\n");
            }
        }
        CsvKind::Summary => {
            out.push_str("provider_model,requests,failures,input,output,reasoning,cache_read,cache_write,avg_ttft_ms,avg_ms\r\n");
            let groups = by_model(rows);
            let mut totals = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
            for g in &groups {
                out.push_str(
                    &[
                        csv_escape(&g.key),
                        g.requests.to_string(),
                        g.failures.to_string(),
                        g.input.to_string(),
                        g.output.to_string(),
                        g.reasoning.to_string(),
                        g.cache_read.to_string(),
                        g.cache_write.to_string(),
                        g.avg_ttft_ms.to_string(),
                        g.avg_ms.to_string(),
                    ]
                    .join(","),
                );
                out.push_str("\r\n");
                totals.0 += g.requests;
                totals.1 += g.failures;
                totals.2 += g.input;
                totals.3 += g.output;
                totals.4 += g.reasoning;
                totals.5 += g.cache_read;
                totals.6 += g.cache_write;
                totals.7 += g.avg_ms * g.requests;
            }
            let avg_ms = totals.7.checked_div(totals.0).unwrap_or(0);
            out.push_str(
                &[
                    "TOTAL".to_string(),
                    totals.0.to_string(),
                    totals.1.to_string(),
                    totals.2.to_string(),
                    totals.3.to_string(),
                    totals.4.to_string(),
                    totals.5.to_string(),
                    totals.6.to_string(),
                    String::new(),
                    avg_ms.to_string(),
                ]
                .join(","),
            );
            out.push_str("\r\n");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn tempdir() -> PathBuf {
        let p = std::env::temp_dir().join(format!("rx-ledger-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn row(ts: i64, prov: &str, model: &str, st: u16, input: u64, out: u64) -> LedgerRow {
        LedgerRow {
            ts,
            prov: prov.into(),
            model: model.into(),
            req: format!("{prov}/{model}"),
            input,
            out,
            st,
            ..Default::default()
        }
    }

    #[test]
    fn append_and_read_roundtrip() {
        let dir = tempdir();
        let r = row(1_800_000_000, "workbuddy", "glm", 200, 10, 20);
        append_row(&dir, &r).unwrap();
        let rows = read_rows(&dir).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].input, 10);
        let s = summarize(&rows);
        assert_eq!(s.requests, 1);
        assert_eq!(s.failures, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn csv_escape_neutralizes_formula() {
        assert_eq!(csv_escape("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("he said \"hi\""), "\"he said \"\"hi\"\"\"");
        assert_eq!(csv_escape("@x"), "'@x");
    }

    #[test]
    fn line_starts_like_expected() {
        let dir = tempdir();
        let r = row(1_800_000_000, "p", "m", 200, 0, 0);
        append_row(&dir, &r).unwrap();
        let path = month_file(&dir, 1_800_000_000);
        let mut text = String::new();
        std::fs::File::open(path)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert!(text.starts_with("{\"t\":1800000000"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summary_groups_and_totals() {
        let rows = vec![
            row(1_700_000_000, "a", "m1", 200, 10, 5),
            row(1_700_000_100, "a", "m1", 500, 20, 0),
            row(1_700_000_200, "b", "m2", 200, 1, 1),
        ];
        let s = summarize(&rows);
        assert_eq!(s.requests, 3);
        assert_eq!(s.failures, 1);
        assert_eq!(s.input, 31);
        let g = by_model(&rows);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].key, "a/m1");
        assert_eq!(g[0].requests, 2);
        assert_eq!(g[0].failures, 1);
        let p = by_provider(&rows);
        assert_eq!(p[0].key, "a");
        let d = by_day(&rows);
        assert_eq!(d.len(), 1);
    }

    #[test]
    fn heatmap_buckets_by_weekday_hour() {
        let ts = 1_700_000_000i64;
        let dt = chrono::DateTime::from_timestamp(ts, 0).unwrap();
        use chrono::{Datelike, Timelike};
        let grid = heatmap(&[row(ts, "a", "m", 200, 0, 0)]);
        assert_eq!(
            grid[dt.weekday().num_days_from_monday() as usize][dt.hour() as usize],
            1
        );
    }

    #[test]
    fn csv_all_and_failures_and_summary() {
        let rows = vec![
            row(1_700_000_000, "a", "m1", 200, 10, 5),
            row(1_700_000_100, "a", "m1", 500, 20, 0),
        ];
        let all = csv_export(&rows, CsvKind::All);
        assert!(all.starts_with('\u{feff}'));
        assert_eq!(all.lines().count(), 3);
        let fails = csv_export(&rows, CsvKind::Failures);
        assert_eq!(fails.lines().count(), 2);
        assert!(fails.contains("500"));
        let sum = csv_export(&rows, CsvKind::Summary);
        assert!(sum.contains("TOTAL"));
        assert!(sum.contains("a/m1,2,1,30,5"));
    }

    #[test]
    fn filter_range_limits_rows() {
        let rows = vec![
            row(100, "a", "m", 200, 0, 0),
            row(200, "a", "m", 200, 0, 0),
            row(300, "a", "m", 200, 0, 0),
        ];
        let f = filter_range(&rows, 150, 250);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].ts, 200);
    }
}
