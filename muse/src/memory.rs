//! The diary's memory. Every finished turn is kept — the writer's actual pen
//! strokes, a transcription of their words, and Tom's reply — so a later
//! incantation ("show me what I wrote about the garden") can conjure the page
//! back in the writer's own hand.
//!
//! Everything lives on the tablet, in plain files under
//! `/home/root/muse-data/memories` (override: `MUSE_MEMORY_DIR`):
//!
//!   index.tsv        one line per memory: id \t transcript \t reply
//!                    (tabs/newlines/backslashes escaped)
//!   <id>.strokes     the pen strokes: one line per stroke, "x,y,r;x,y,r;…"
//!
//! Delete the directory and the diary forgets. `MUSE_MEMORY=off` disables
//! remembering entirely (no storage, no context sent with requests).

use std::io::Write as _;
use std::path::PathBuf;

/// Newest memories the diary keeps. Older pages are forgotten (pruned).
const MAX_MEMORIES: usize = 400;
/// Decimation: drop replay points closer than this (px) to the last kept one.
/// Handwriting stays faithful; files shrink several-fold.
const MIN_POINT_DIST2: i64 = 9;

pub type Strokes = Vec<Vec<(i32, i32, i32)>>;

#[derive(Clone)]
pub struct Entry {
    /// Unix seconds when the page was committed. Also the strokes filename.
    pub id: u64,
    /// The conversation (session) this turn belongs to — its start time. 0 for
    /// legacy turns saved before sessions existed.
    pub session: u64,
    pub transcript: String,
    pub reply: String,
}

/// A saved conversation for the Chats list.
pub struct SessionInfo {
    pub id: u64,
    pub title: String,
}

pub struct MemoryStore {
    dir: PathBuf,
    pub entries: Vec<Entry>,
}

impl MemoryStore {
    /// Open (or start) the diary's memory. Returns None when memory is off.
    pub fn open() -> Option<Self> {
        match std::env::var("MUSE_MEMORY").as_deref() {
            Ok("off") | Ok("0") | Ok("no") | Ok("false") => return None,
            _ => {}
        }
        let dir = std::env::var("MUSE_MEMORY_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("/home/root/muse-data/memories"));
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("muse: memory disabled ({}: {e})", dir.display());
            return None;
        }
        let mut store = Self { dir, entries: Vec::new() };
        store.load();
        Some(store)
    }

    fn index_path(&self) -> PathBuf {
        self.dir.join("index.tsv")
    }

    fn strokes_path(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.strokes"))
    }

    fn load(&mut self) {
        let Ok(text) = std::fs::read_to_string(self.index_path()) else { return };
        for line in text.lines() {
            // New format: id \t session \t transcript \t reply
            // Legacy format: id \t transcript \t reply  (session = 0)
            let cols: Vec<&str> = line.splitn(4, '\t').collect();
            let (id, session, t, r) = match cols.as_slice() {
                [id, session, t, r] => (id, session.parse().unwrap_or(0), *t, *r),
                [id, t, r] => (id, 0u64, *t, *r),
                _ => continue,
            };
            let Ok(id) = id.parse() else { continue };
            self.entries.push(Entry { id, session, transcript: unescape(t), reply: unescape(r) });
        }
        self.gc_orphan_strokes();
    }

    /// Sweep away orphaned stroke files: any `<digits>.strokes` in the memory
    /// dir whose id no longer appears in `entries` (e.g. a page lost to index
    /// corruption would otherwise leak its stroke file forever). Deliberately
    /// narrow: only files matching the exact `<digits>.strokes` pattern are
    /// touched, never anything else in the directory.
    fn gc_orphan_strokes(&self) {
        let ids: std::collections::HashSet<u64> = self.entries.iter().map(|e| e.id).collect();
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return };
        for entry in rd.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            let Some(stem) = name.strip_suffix(".strokes") else { continue };
            if stem.is_empty() || !stem.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let Ok(id) = stem.parse::<u64>() else { continue };
            if !ids.contains(&id) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }

    /// Remember a finished turn. Strokes are decimated before writing.
    pub fn append(&mut self, id: u64, session: u64, transcript: &str, reply: &str, strokes: &Strokes) {
        let thin = decimate(strokes);
        let mut lines = String::new();
        for s in &thin {
            let mut first = true;
            for &(x, y, r) in s {
                if !first {
                    lines.push(';');
                }
                lines.push_str(&format!("{x},{y},{r}"));
                first = false;
            }
            lines.push('\n');
        }
        // Write the strokes first, then commit the index — and if the commit
        // fails, remove the just-written strokes so it can't linger as an
        // orphan.
        if let Err(e) = std::fs::write(self.strokes_path(id), lines) {
            eprintln!("muse: memory strokes not kept: {e}");
        }
        let entry = Entry { id, session, transcript: transcript.to_string(), reply: reply.to_string() };
        self.entries.push(entry);
        // Grow the index by rewriting it atomically (tmp + rename) from the
        // in-memory entries, which stay authoritative. A raw append could leave
        // a half-written final line with no trailing '\n', so the next append
        // would concatenate and load()'s splitn(4,'\t') would mis-parse it; an
        // atomic rewrite can't. O(n) per append is fine at this scale.
        if let Err(e) = self.rewrite_index() {
            eprintln!("muse: memory not kept: {e}");
            self.entries.pop();
            let _ = std::fs::remove_file(self.strokes_path(id));
            return;
        }
        self.prune();
    }

    /// Forget the oldest pages beyond MAX_MEMORIES.
    fn prune(&mut self) {
        if self.entries.len() <= MAX_MEMORIES {
            return;
        }
        let drop_n = self.entries.len() - MAX_MEMORIES;
        for e in &self.entries[..drop_n] {
            let _ = std::fs::remove_file(self.strokes_path(e.id));
        }
        self.entries.drain(..drop_n);
        if let Err(e) = self.rewrite_index() {
            eprintln!("muse: memory rewrite failed: {e}");
        }
    }

    /// Forget an entire conversation: drop all its turns (and their stroke
    /// files) and rewrite the index. Returns how many turns were removed.
    pub fn delete_session(&mut self, session: u64) -> usize {
        let mut removed_ids = Vec::new();
        self.entries.retain(|e| {
            if e.session == session {
                removed_ids.push(e.id);
                false
            } else {
                true
            }
        });
        for id in &removed_ids {
            let _ = std::fs::remove_file(self.strokes_path(*id));
        }
        if !removed_ids.is_empty() {
            if let Err(e) = self.rewrite_index() {
                eprintln!("muse: memory rewrite failed: {e}");
            }
        }
        removed_ids.len()
    }

    /// Forget a single turn by id (undo of the last exchange): drop its entry
    /// and stroke file, rewrite the index. Returns true if an entry was removed.
    pub fn delete_entry(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        if self.entries.len() == before {
            return false;
        }
        let _ = std::fs::remove_file(self.strokes_path(id));
        if let Err(e) = self.rewrite_index() {
            eprintln!("muse: memory rewrite failed: {e}");
        }
        true
    }

    /// Rewrite index.tsv from the in-memory entries (after an append, delete or
    /// prune). Written atomically: stream into a sibling temp file, flush and
    /// fsync it, then rename it over index.tsv (atomic on one filesystem). A
    /// crash or power-loss mid-write can therefore never leave a truncated or
    /// empty index that would lose the entire diary on the next load().
    fn rewrite_index(&self) -> std::io::Result<()> {
        let mut out = String::new();
        for e in &self.entries {
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                e.id,
                e.session,
                escape(&e.transcript),
                escape(&e.reply)
            ));
        }
        let tmp = self.dir.join("index.tsv.tmp");
        {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(out.as_bytes())?;
            f.flush()?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, self.index_path())
    }

    /// Load the pen strokes of one remembered page.
    pub fn strokes(&self, id: u64) -> Option<Strokes> {
        let text = std::fs::read_to_string(self.strokes_path(id)).ok()?;
        let mut strokes = Vec::new();
        for line in text.lines() {
            let mut stroke = Vec::new();
            for pt in line.split(';') {
                let mut n = pt.split(',');
                let (Some(x), Some(y), Some(r)) = (n.next(), n.next(), n.next()) else {
                    continue;
                };
                if let (Ok(x), Ok(y), Ok(r)) = (x.parse(), y.parse(), r.parse()) {
                    stroke.push((x, y, r));
                }
            }
            if !stroke.is_empty() {
                strokes.push(stroke);
            }
        }
        Some(strokes)
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// The current conversation as (transcript, reply) pairs, oldest first.
    /// Walks newest→oldest keeping non-empty turns, but stops when the gap to
    /// the next-older kept turn exceeds `session_gap_secs` — that marks where
    /// an earlier, separate conversation ended. Capped at `n` turns.
    pub fn recent_dialogue(&self, n: usize, session_gap_secs: u64, min_id: u64) -> Vec<(String, String)> {
        let mut picked: Vec<&Entry> = Vec::new();
        let mut prev_id: Option<u64> = None;
        for e in self.entries.iter().rev() {
            if e.id < min_id {
                break; // older than the current conversation's start
            }
            if e.transcript.is_empty() {
                continue;
            }
            if let Some(p) = prev_id {
                if p.saturating_sub(e.id) > session_gap_secs {
                    break;
                }
            }
            prev_id = Some(e.id);
            picked.push(e);
            if picked.len() >= n {
                break;
            }
        }
        picked
            .into_iter()
            .rev()
            .map(|e| (e.transcript.clone(), e.reply.clone()))
            .collect()
    }

    /// Saved conversations, newest first, titled by their first question.
    pub fn sessions(&self) -> Vec<SessionInfo> {
        let mut out: Vec<SessionInfo> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for e in self.entries.iter().rev() {
            if seen.insert(e.session) {
                let title = self
                    .entries
                    .iter()
                    .find(|x| x.session == e.session && !x.transcript.trim().is_empty())
                    .map(|x| one_line(&x.transcript, 42))
                    .unwrap_or_else(|| "(untitled)".to_string());
                out.push(SessionInfo { id: e.session, title });
            }
        }
        out
    }

    /// All (transcript, reply) turns of one conversation, oldest first.
    pub fn session_turns(&self, session: u64) -> Vec<(String, String)> {
        self.entries
            .iter()
            .filter(|e| e.session == session && !e.transcript.trim().is_empty())
            .map(|e| (e.transcript.clone(), e.reply.clone()))
            .collect()
    }

    /// The catalog shown to the oracle so it can pick a page to conjure:
    /// numbered newest-first. Returns (lines, ids) where ids[i] belongs to
    /// catalog number i+1.
    pub fn catalog(&self, max: usize) -> (Vec<String>, Vec<u64>) {
        let mut lines = Vec::new();
        let mut ids = Vec::new();
        for (i, e) in self.entries.iter().rev().take(max).enumerate() {
            let gist = if e.transcript.trim().is_empty() {
                format!("(reply: {})", one_line(&e.reply, 70))
            } else {
                one_line(&e.transcript, 70)
            };
            // One entry per line: the catalog is a numbered list the model
            // reads back, so a gist must never carry its own newline.
            lines.push(format!("{}. {} — {}", i + 1, spoken_date(e.id), gist));
            ids.push(e.id);
        }
        (lines, ids)
    }
}

/// Collapse whitespace (incl. newlines) to single spaces and cap at `max`
/// chars, so a multi-line transcript stays one catalog line.
fn one_line(s: &str, max: usize) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}

fn decimate(strokes: &Strokes) -> Strokes {
    strokes
        .iter()
        .map(|s| {
            let mut out: Vec<(i32, i32, i32)> = Vec::new();
            for (i, &(x, y, r)) in s.iter().enumerate() {
                let keep = match out.last() {
                    None => true,
                    Some(&(lx, ly, _)) => {
                        let (dx, dy) = ((x - lx) as i64, (y - ly) as i64);
                        dx * dx + dy * dy >= MIN_POINT_DIST2 || i == s.len() - 1
                    }
                };
                if keep {
                    out.push((x, y, r));
                }
            }
            out
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r")
}

fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// "the 6th of July, in the evening" — how the diary speaks of a moment.
/// Local time via libc so the device's timezone is respected; the writer can
/// nudge it with MUSE_TZ_OFFSET (hours) if the tablet clock runs on UTC.
pub fn spoken_date(id: u64) -> String {
    let offset: i64 = std::env::var("MUSE_TZ_OFFSET")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .map(|h| (h * 3600.0) as i64)
        .unwrap_or(0);
    let t = id as i64 + offset;
    let (y, mo, d, h) = civil(t);
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September",
        "October", "November", "December",
    ];
    let suffix = match d {
        11..=13 => "th",
        _ => match d % 10 {
            1 => "st",
            2 => "nd",
            3 => "rd",
            _ => "th",
        },
    };
    let tod = match h {
        0..=4 => "in the small hours",
        5..=11 => "in the morning",
        12..=17 => "in the afternoon",
        18..=21 => "in the evening",
        _ => "late at night",
    };
    let _ = y;
    format!("the {d}{suffix} of {}, {tod}", MONTHS[(mo - 1) as usize])
}

/// Days-since-epoch to civil date (Howard Hinnant's algorithm) + hour of day.
fn civil(secs: i64) -> (i64, i64, i64, i64) {
    let days = secs.div_euclid(86400);
    let hour = secs.rem_euclid(86400) / 3600;
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d, hour)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_store(name: &str) -> MemoryStore {
        let dir =
            std::env::temp_dir().join(format!("muse-mem-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        MemoryStore { dir, entries: Vec::new() }
    }

    #[test]
    fn round_trip_and_reload() {
        let mut s = tmp_store("rt");
        let strokes: Strokes = vec![vec![(10, 20, 3), (14, 24, 3), (100, 120, 2)]];
        s.append(1751856000, 0, "hello\ttom\nnew\rline", "Hello. Who writes?", &strokes);
        let dir = s.dir.clone();

        let mut s2 = MemoryStore { dir, entries: Vec::new() };
        s2.load();
        assert_eq!(s2.entries.len(), 1);
        assert_eq!(s2.entries[0].transcript, "hello\ttom\nnew\rline");
        assert_eq!(s2.entries[0].reply, "Hello. Who writes?");
        let back = s2.strokes(1751856000).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].first(), Some(&(10, 20, 3)));
        assert_eq!(back[0].last(), Some(&(100, 120, 2)));
        let _ = std::fs::remove_dir_all(&s2.dir);
    }

    #[test]
    fn decimation_keeps_endpoints_drops_dense() {
        let dense: Strokes = vec![(0..100).map(|i| (i, 0, 3)).collect()];
        let thin = decimate(&dense);
        assert!(thin[0].len() < 40, "kept too many: {}", thin[0].len());
        assert_eq!(thin[0].first(), Some(&(0, 0, 3)));
        assert_eq!(thin[0].last(), Some(&(99, 0, 3)));
    }

    #[test]
    fn prune_forgets_oldest() {
        let mut s = tmp_store("prune");
        for i in 0..(MAX_MEMORIES + 5) as u64 {
            s.append(i + 1, 0, "t", "r", &vec![vec![(1, 1, 1)]]);
        }
        assert_eq!(s.entries.len(), MAX_MEMORIES);
        assert_eq!(s.entries[0].id, 6);
        assert!(!s.strokes_path(1).exists());
        assert!(s.strokes_path(6).exists());
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[test]
    fn catalog_is_numbered_newest_first() {
        let mut s = tmp_store("catalog");
        s.append(1751856000, 0, "about the garden", "…", &vec![vec![(1, 1, 1)]]);
        s.append(1751942400, 0, "about the rain", "…", &vec![vec![(1, 1, 1)]]);
        let (lines, ids) = s.catalog(10);
        assert_eq!(ids, vec![1751942400, 1751856000]);
        assert!(lines[0].starts_with("1. "));
        assert!(lines[0].contains("about the rain"));
        assert!(lines[1].contains("about the garden"));
        let _ = std::fs::remove_dir_all(&s.dir);
    }

    #[test]
    fn spoken_dates_read_like_a_diary() {
        // 2026-07-06 23:30 UTC.
        let s = spoken_date(1783467000);
        assert!(s.contains("of July"), "{s}");
        assert!(s.contains("6th") || s.contains("7th"), "{s}");
    }

    fn store_with(entries: Vec<Entry>) -> MemoryStore {
        MemoryStore { dir: std::path::PathBuf::from("/tmp/muse-test"), entries }
    }
    fn e(id: u64, t: &str, r: &str) -> Entry {
        Entry { id, session: 0, transcript: t.into(), reply: r.into() }
    }

    #[test]
    fn dialogue_stops_at_a_conversation_gap() {
        // ids are unix seconds; a >600s gap separates two conversations.
        let s = store_with(vec![
            e(1000, "old q", "old a"),
            e(5000, "new q1", "new a1"),
            e(5060, "new q2", "new a2"),
        ]);
        let d = s.recent_dialogue(10, 600, 0);
        assert_eq!(
            d,
            vec![
                ("new q1".to_string(), "new a1".to_string()),
                ("new q2".to_string(), "new a2".to_string()),
            ]
        );
    }

    #[test]
    fn dialogue_respects_the_turn_cap() {
        let s = store_with(vec![e(10, "a", "1"), e(20, "b", "2"), e(30, "c", "3")]);
        let d = s.recent_dialogue(2, 600, 0);
        assert_eq!(
            d,
            vec![("b".to_string(), "2".to_string()), ("c".to_string(), "3".to_string())]
        );
    }
}
