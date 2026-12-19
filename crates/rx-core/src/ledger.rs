//! Usage ledger: one JSON object per line, monthly files.

use serde::{Deserialize, Serialize};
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Summary {
    pub requests: u64,
    pub failures: u64,
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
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

pub fn summarize(rows: &[LedgerRow]) -> Summary {
    let mut s = Summary::default();
    for r in rows {
        s.requests += 1;
        if r.st >= 400 {
            s.failures += 1;
        }
        s.input += r.input;
        s.output += r.out;
        s.reasoning += r.reas;
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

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

    fn tempdir() -> PathBuf {
        let p = std::env::temp_dir().join(format!("rx-ledger-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn append_and_read_roundtrip() {
        let dir = tempdir();
        let row = LedgerRow {
            ts: 1_800_000_000,
            prov: "workbuddy".into(),
            model: "glm".into(),
            req: "workbuddy/glm".into(),
            input: 10,
            out: 20,
            st: 200,
            ..Default::default()
        };
        append_row(&dir, &row).unwrap();
        let rows = read_rows(&dir).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].input, 10);
        assert_eq!(rows[0].prov, "workbuddy");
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
    }

    #[test]
    fn line_starts_like_expected() {
        let dir = tempdir();
        let row = LedgerRow {
            ts: 1_800_000_000,
            prov: "p".into(),
            model: "m".into(),
            req: "p/m".into(),
            ..Default::default()
        };
        append_row(&dir, &row).unwrap();
        let path = month_file(&dir, 1_800_000_000);
        let mut text = String::new();
        std::fs::File::open(path)
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert!(text.starts_with("{\"t\":1800000000"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
