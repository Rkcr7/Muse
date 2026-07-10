//! muse — the diary of Tom Riddle, for the reMarkable Paper Pro.
//!
//! Write on the page with the pen. After a pause the diary drinks your ink,
//! and an answer writes itself onto the page in a flowing hand, then fades.
//!
//! Two display backends (picked at runtime): windowed via qtfb/AppLoad when
//! QTFB_KEY is set, or full takeover via the vendor engine (quill) when
//! built with --features takeover and launched with xochitl stopped.

mod diagram;
mod display;
mod fb;
mod help;
mod ink;
mod markdown;
mod memory;
mod notebook;
mod oracle;
mod panel;
mod pen;
mod power;
mod qtfb;
mod script;
mod surface;
mod theme;
mod touch;
mod transcript;
mod typeset;
mod ui;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ab_glyph::FontRef;

use fb::{BBox, SCREEN_H, SCREEN_W};
use oracle::Event;
use surface::{Surface, BLACK, FADED, WHITE};

const FONT_TTF: &[u8] = include_bytes!("../fonts/DancingScript.ttf");
const PNG_PATH: &str = "/tmp/muse-page.png";

/// How long the pen must rest before a page commits and sends to the model —
/// the biggest controllable latency. Config: MUSE_IDLE_COMMIT_MS (clamped
/// 500..=6000), default 2000. Shorter = snappier; too short fires mid-thought.
fn idle_commit_dur() -> Duration {
    let ms = std::env::var("MUSE_IDLE_COMMIT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&v| (500..=6000).contains(&v))
        .unwrap_or(2000);
    Duration::from_millis(ms)
}
/// How long the diary waits on a silent oracle before giving up on the turn.
/// Generous: thinking models can lead with a long silence.
const ORACLE_PATIENCE: Duration = Duration::from_secs(120);
const MARGIN_X: i32 = 120;
/// How little vertical room (px) must remain below the last content before the
/// NEXT pen stroke starts a fresh page. Small = use nearly the whole page and
/// keep follow-ups on the same sheet; only turn when there's genuinely no room
/// left for another line. This is the SINGLE source for the page-full decision.
const PAGE_FULL_MARGIN: i32 = 80;
/// How many times a failed turn is silently re-sent before showing the "couldn't
/// reach the model" note — rides over a transient network/upstream hiccup.
const MAX_TURN_RETRIES: u32 = 2;
/// Window for a second power press to count as a double-press (crispen refresh)
/// rather than sleep. A lone press sleeps once this elapses.
const DOUBLE_PRESS: Duration = Duration::from_millis(800);

/// Reply text size in px. Config: MUSE_REPLY_PX (clamped 24..=200), default 84.
fn reply_px() -> f32 {
    std::env::var("MUSE_REPLY_PX")
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|&v| (24.0..=200.0).contains(&v))
        .unwrap_or(84.0)
}

/// Dissolve/fade animation length. Config: MUSE_FADE_STAGES (clamped 1..=40).
/// Fewer stages = snappier fade. `default` differs per phase (commit vs reply).
fn fade_stages(default: u32) -> u32 {
    std::env::var("MUSE_FADE_STAGES")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|&v| (1..=40).contains(&v))
        .unwrap_or(default)
}

/// Per-line delay (ms) when revealing a reply — the streaming feel. Config:
/// MUSE_STREAM_MS (0 = show instantly, clamped to 400), default 25.
fn stream_ms() -> u64 {
    std::env::var("MUSE_STREAM_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(|v| v.min(400))
        .unwrap_or(25)
}

/// Pen stroke radius in px: the radius at the lightest touch, and at full
/// pressure — the ink thickens as you press. The brush is integer-radius, so a
/// radius `r` paints a stroke `2r+1` px wide (1 -> 3px, 2 -> 5px, 3 -> 7px).
/// Config: MUSE_PEN_MIN (default 2) and MUSE_PEN_MAX (default 3), each clamped
/// 1..=12, with MAX never below MIN. Read once at startup, never per pen point.
fn pen_radius_range() -> (i32, i32) {
    let env = |key: &str, default: i32| {
        std::env::var(key)
            .ok()
            .and_then(|v| v.parse::<i32>().ok())
            .filter(|&v| (1..=12).contains(&v))
            .unwrap_or(default)
    };
    let min = env("MUSE_PEN_MIN", 2);
    let max = env("MUSE_PEN_MAX", 3).max(min);
    (min, max)
}

/// Map a pressure reading in `0..=scale` onto the configured radius range.
fn pen_radius(pressure: i32, scale: i32, min: i32, max: i32) -> i32 {
    min + pressure.clamp(0, scale) * (max - min) / scale.max(1)
}

/// Reply font bytes. The default reply face is **Kalam** (a warm handwriting
/// font shipped in `fonts/`). Config: MUSE_REPLY_FONT = any .ttf filename in the
/// app dir (checked in `.` and `fonts/`, since the launcher cd's to the app
/// dir). Falls back to the built-in Dancing Script if neither is readable.
fn load_font_bytes() -> Vec<u8> {
    let name = std::env::var("MUSE_REPLY_FONT")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Kalam-Regular.ttf".to_string());
    for p in [name.clone(), format!("fonts/{name}")] {
        if let Ok(b) = std::fs::read(&p) {
            eprintln!("muse: reply font = {p}");
            return b;
        }
    }
    eprintln!("muse: reply font {name:?} not found; using built-in Dancing Script");
    FONT_TTF.to_vec()
}

/// Load a font named by `env_key` (a .ttf filename in the app dir or fonts/),
/// falling back to `default_file`, then to the built-in. Used for the code font.
fn load_named_font_bytes(env_key: &str, default_file: &str) -> Vec<u8> {
    let name = std::env::var(env_key)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default_file.to_string());
    for p in [name.clone(), format!("fonts/{name}")] {
        if let Ok(b) = std::fs::read(&p) {
            eprintln!("muse: {env_key} = {p}");
            return b;
        }
    }
    eprintln!("muse: {env_key} font {name:?} not found; using built-in");
    FONT_TTF.to_vec()
}

const USAGE: &str = "\
muse — the diary of Tom Riddle

usage:
  muse                      open the diary (windowed when AppLoad sets
                              QTFB_KEY, otherwise takeover via libquill)
  muse --oracle-test [PNG]  run one oracle turn against PNG (default
                              /tmp/muse-page.png) and print the streamed
                              reply; verifies key + endpoint + model
  muse --version            print the version

configuration lives in oracle.env next to the binary — see
oracle.env.example for every MUSE_* variable.
";

type OracleRx = mpsc::Receiver<Result<Event, String>>;

/// Snapshot of the page taken just before a turn's question was written, so the
/// whole exchange (question + its answer) can be undone as one unit.
struct TurnCheckpoint {
    /// The live page framebuffer as it was before the question.
    fb: Vec<u8>,
    /// Notebook leaf count before the turn; any extra leaves are its overflow.
    leaf_count: usize,
    /// Content bottom on the live page before the question.
    live_bottom: i32,
    /// Memory entry id of the completed turn (to forget it); 0 if none saved.
    turn_id: u64,
}

enum State {
    Listening { last_pen: Option<Instant> },
    Drinking { stage: u32, next: Instant, region: BBox, rx: OracleRx },
    Thinking { rx: OracleRx, pulse: Instant, blot_on: bool, since: Instant },
    Replying { plan: WritePlan, next: Instant, rx: Option<OracleRx> },
    /// Reveal the typeset reply line-by-line (the streaming feel): draw one
    /// line per tick with a partial update, page-turning when the page fills.
    Revealing { lines: Vec<typeset::TLine>, idx: usize, y: i32, next: Instant },
    Lingering { until: Instant, region: BBox },
    FadingReply { stage: u32, next: Instant, region: BBox },
    /// The guide panel. `panel: None` = dismissed, waiting for pen-up so the
    /// dismissing touch doesn't leave a mark on the page.
    Help { panel: Option<help::Help>, until: Instant },
    /// A remembered page rising through the paper: date, the writer's own
    /// past ink, Tom's old reply — all in faded ink. `saved` is today's page.
    Conjuring { plan: ConjurePlan, next: Instant, saved: Vec<u8> },
    /// The conjured memory rests on the page. Pen contact (or time) dissolves
    /// it and today's page returns. `saved: None` = dismissed, waiting pen-up.
    MemoryShown { saved: Option<Vec<u8>>, until: Instant, region: BBox },
}

/// A memory being rewritten onto the page: pre-positioned strokes with their
/// original radii, drawn in faded ink.
struct ConjurePlan {
    strokes: Vec<Vec<(i32, i32, i32)>>,
    stroke_i: usize,
    point_i: usize,
    region: BBox,
}

struct WritePlan {
    strokes: Vec<Vec<(i32, i32)>>,
    stroke_i: usize,
    point_i: usize,
    region: BBox,
    /// Where the next streamed chunk's first line starts.
    next_y: i32,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        // Diagnostic: run one oracle turn and print the streamed chunks.
        // Lets you verify your endpoint + key + model before ever launching
        // the diary. No display needed.
        Some("--oracle-test") => {
            let png = args.get(2).map(String::as_str).unwrap_or(PNG_PATH);
            std::process::exit(oracle_test(png));
        }
        // Off-device test: render a whole markdown reply (prose + ```draw) to a
        // page PNG through the real layout pipeline.
        //   muse --reply-test reply.md [out.png]
        Some("--reply-test") => {
            let inp = args.get(2).map(String::as_str).unwrap_or("/tmp/muse-reply.md");
            let outp = args.get(3).map(String::as_str).unwrap_or("/tmp/muse-reply.png");
            let md = std::fs::read_to_string(inp).unwrap_or_default();
            let font = FontRef::try_from_slice(FONT_TTF).expect("font");
            let mono_bytes = load_named_font_bytes("MUSE_CODE_FONT", "SpaceMono-Regular.ttf");
            let mono = FontRef::try_from_slice(&mono_bytes).unwrap_or_else(|_| font.clone());
            match render_markdown_png(&md, &font, &mono, outp) {
                Ok(()) => {
                    println!("wrote {outp}");
                    return;
                }
                Err(e) => {
                    eprintln!("reply-test failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        // Off-device test: render a draw block file to a PNG. No display needed.
        //   muse --draw-test in.draw [out.png]
        Some("--draw-test") => {
            let inp = args.get(2).map(String::as_str).unwrap_or("/tmp/muse.draw");
            let outp = args.get(3).map(String::as_str).unwrap_or("/tmp/muse-draw.png");
            let text = std::fs::read_to_string(inp).unwrap_or_default();
            let lines: Vec<String> = text.lines().map(String::from).collect();
            let font = FontRef::try_from_slice(FONT_TTF).expect("font");
            match diagram::render_png(&lines, &font, 1000, 750, outp) {
                Ok(()) => {
                    println!("wrote {outp}");
                    return;
                }
                Err(e) => {
                    eprintln!("draw-test failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        Some("--version" | "-V") => {
            println!("muse {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--help" | "-h") => {
            print!("{USAGE}");
            return;
        }
        Some(flag) if flag.starts_with('-') => {
            eprintln!("muse: unknown flag {flag}\n");
            eprint!("{USAGE}");
            std::process::exit(2);
        }
        _ => {}
    }
    if let Err(e) = run() {
        eprintln!("muse: fatal: {e}");
        std::process::exit(1);
    }
}

fn oracle_test(png: &str) -> i32 {
    let store = memory::MemoryStore::open();
    let o = match oracle::Oracle::spawn(store.is_some()) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("oracle spawn failed: {e}");
            return 1;
        }
    };
    let ctx = build_ctx(&store, 0);
    let (tx, rx) = mpsc::channel();
    let t0 = Instant::now();
    o.ask(png, &ctx, tx, Arc::new(AtomicBool::new(false)));
    let mut got = String::new();
    loop {
        match rx.recv() {
            Ok(Ok(Event::Ink(chunk))) => {
                if got.is_empty() {
                    eprintln!("first chunk +{}ms", t0.elapsed().as_millis());
                }
                print!("{chunk} ");
                use std::io::Write as _;
                let _ = std::io::stdout().flush();
                got.push_str(&chunk);
            }
            Ok(Ok(Event::Show(id))) => {
                println!("[would conjure memory {id} — {}]", memory::spoken_date(id));
                got.push_str("(show)");
            }
            Ok(Ok(Event::Transcript(t))) => eprintln!("\n[transcript] {t}"),
            Ok(Err(e)) => {
                eprintln!("\noracle error: {e}");
                return 1;
            }
            Err(_) => break, // disconnected = reply complete
        }
    }
    println!("\n--- reply complete ({}ms, {} chars) ---", t0.elapsed().as_millis(), got.len());
    if got.trim().is_empty() { 1 } else { 0 }
}

/// What the diary sends alongside the page: its memory of recent turns and
/// the catalog the oracle picks conjured pages from. Empty when memory is off.
fn build_ctx(store: &Option<memory::MemoryStore>, conv_start: u64) -> oracle::TurnContext {
    let Some(s) = store else { return oracle::TurnContext::default() };
    let turns: usize = std::env::var("MUSE_MEMORY_TURNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(12);
    let gap_secs: u64 = std::env::var("MUSE_SESSION_GAP_MINS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(|m| m * 60)
        .unwrap_or(30 * 60);
    oracle::TurnContext {
        // conv_start filters out turns from before the current session (＋New).
        history: s.recent_dialogue(turns, gap_secs, conv_start),
        // No catalog: it leaked ALL past pages to the model regardless of
        // session (a leftover from riddle's recall feature). Only the current
        // session's history is sent, so ＋New truly starts clean.
        catalog_lines: Vec::new(),
        catalog_ids: Vec::new(),
    }
}

/// Current unix time in seconds (for session ids / conversation boundaries).
fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn run() -> std::io::Result<()> {
    // Owned bytes (built-in or a user font from the app dir) that `font` borrows
    // for the rest of run(); see load_font_bytes / MUSE_REPLY_FONT.
    let font_bytes = load_font_bytes();
    let font = FontRef::try_from_slice(&font_bytes)
        .or_else(|_| FontRef::try_from_slice(FONT_TTF))
        .map_err(std::io::Error::other)?;
    // The monospace face for code blocks (MUSE_CODE_FONT, default Space Mono).
    let mono_bytes = load_named_font_bytes("MUSE_CODE_FONT", "SpaceMono-Regular.ttf");
    let mono = FontRef::try_from_slice(&mono_bytes)
        .or_else(|_| FontRef::try_from_slice(FONT_TTF))
        .map_err(std::io::Error::other)?;
    // Read once (not per-loop): the pen-rest delay before a page commits/sends.
    let idle_commit = idle_commit_dur();

    let (disp, mut surf) = display::Display::open()?;
    let takeover = matches!(disp, display::Display::Quill);
    eprintln!(
        "muse: display {} ({}x{} stride {})",
        if takeover { "quill/takeover" } else { "qtfb" },
        surf.w,
        surf.h,
        surf.stride
    );

    let mut pen_dev = match pen::PenDevice::open() {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("muse: raw pen unavailable ({e}), falling back to qtfb pen events");
            None
        }
    };
    // Takeover mode: touch is ours too; 5-finger tap = quit.
    let mut touch_dev = if takeover { touch::TouchDevice::open().ok() } else { None };
    // Takeover mode: the power button is ours too (sleep page + suspend).
    let mut power_dev = if takeover {
        power::PowerButton::open().map_err(|e| eprintln!("muse: no power button ({e})")).ok()
    } else {
        None
    };
    // Ignore power presses briefly after a wake: the waking press itself (and
    // key bounce) arrives on our grabbed fd and must not re-suspend.
    let mut power_grace = Instant::now();
    // When the first power press landed, so a quick second press can be read as
    // a double-press (crispen) rather than sleep. `None` = no press pending.
    let mut power_press_at: Option<Instant> = None;

    let sigterm = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&sigterm))?;
    signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&sigterm))?;

    // Blank page.
    surf.fill_rect(0, 0, SCREEN_W, SCREEN_H, WHITE);
    disp.update_all(surf.w, surf.h);

    // The diary's memory (None = MUSE_MEMORY=off or the dir is unusable).
    let mut store = memory::MemoryStore::open();
    if let Some(ref s) = store {
        eprintln!("muse: memory holds {} pages", s.entries.len());
    }

    // Warm the oracle now: pi loads Node + extensions + codex auth ONCE here,
    // while you're still picking up the pen, so replies pay only model latency.
    let oracle = match oracle::Oracle::spawn(store.is_some()) {
        Ok(o) => {
            eprintln!("muse: oracle ready");
            Some(o)
        }
        Err(e) => {
            eprintln!("muse: oracle spawn failed: {e}");
            None
        }
    };

    let mut user_ink = ink::Ink::new();
    // The conversation notebook: each finished turn (your ink + Muse's reply)
    // is kept as a page strip instead of being wiped. Empty until the first
    // turn completes.
    let mut nb = notebook::Notebook::new(SCREEN_H as i32, surf.w * surf.bpp());
    // Pen thickness, resolved once: the ink radius at the lightest touch and at
    // full pressure (MUSE_PEN_MIN / MUSE_PEN_MAX).
    let (pen_min, pen_max) = pen_radius_range();

    // Live-page geometry: `live_bottom` is the screen row below the last
    // content on the current page; `reply_y0` is where the reply begins.
    let mut live_bottom: i32 = ui::CONTENT_TOP; // top margin, just below the bar
    let mut reply_y0: i32 = 0;
    // While flipping back through history, the live (writing) page is snapshotted
    // here so the next pen stroke restores it exactly — flipping never loses work.
    let mut live_snapshot: Option<Vec<u8>> = None;
    // Chats drawer: when open, `drawer` holds the visible rows + pager hit
    // regions, `drawer_page` the current list page, and `drawer_under` the page
    // snapshot to restore on close.
    let mut drawer: Option<ui::DrawerHits> = None;
    let mut drawer_page: usize = 0;
    let mut drawer_under: Vec<u8> = Vec::new();
    // Progressive reveal (streaming): laid-out lines waiting to be inked, the
    // current draw y, how many reply blocks have been laid out, and the pace
    // clock. Reset at the start of each turn.
    let mut reveal_q: Vec<typeset::TLine> = Vec::new();
    let mut reveal_y: i32 = 0;
    let mut revealed_blocks: usize = 0;
    let mut reveal_next = Instant::now();
    // Whether the reply contains color (headings/code) → do a color-commit
    // refresh after it streams in (the slow color pass happens once, at the end).
    let mut reveal_color = false;
    // Notebook page count at the start of this turn, so a multi-page answer can
    // snap back to its first page (your question + the start of the answer) when
    // it finishes, instead of leaving you stranded on the last page.
    let mut turn_first_page: usize = 0;
    // Start of the current conversation (unix secs). Each launch begins a fresh
    // session; ＋New starts another. The model only sees this session's turns;
    // past sessions live in the Chats drawer.
    let mut conv_start: u64 = now_secs();
    let mut state = State::Listening { last_pen: None };
    let mut pen_down = false;
    // The turn being remembered: strokes captured at commit, transcript and
    // reply accumulated as they stream, stored when the turn completes.
    let mut turn_id: u64 = 0;
    let mut turn_strokes: memory::Strokes = Vec::new();
    let mut turn_reply = String::new();
    let mut turn_transcript: Option<String> = None;
    let mut turn_failed = false;
    // How many times THIS turn has been silently re-sent after a failure with
    // nothing inked yet. Reset when a new turn starts; drives the auto-retry that
    // rides over a transient "couldn't reach the model" hiccup.
    let mut turn_retries: u32 = 0;
    // Undo of a whole exchange. `pending_restore` is captured on the first pen
    // stroke of a new question (the clean page before it); once that turn's
    // answer finishes it becomes `undo_turn`, the point Undo rolls back to when
    // there's no in-progress ink left to undo stroke-by-stroke.
    let mut pending_restore: Option<TurnCheckpoint> = None;
    let mut undo_turn: Option<TurnCheckpoint> = None;
    // Cancellation flag for the in-flight turn: set true to tell the oracle to
    // stop streaming (undo / ＋New / opening another chat while a reply is live).
    let mut turn_cancel: Arc<AtomicBool> = Arc::new(AtomicBool::new(false));
    // Raw stylus contact, tracked in every state (the guide dismisses on it).
    // `stylus_on` is the level; `stylus_tapped` latches any contact seen this
    // loop iteration, so a tap that starts AND ends within one drain still
    // registers.
    let mut stylus_on = false;
    let mut stylus_tapped = false;
    let mut ink_dirty = BBox::empty();
    let mut last_flush = Instant::now();
    // Takeover swaps are cheap and synchronous; qtfb needs coalescing.
    let flush_every = if takeover { Duration::from_millis(8) } else { Duration::from_millis(35) };

    eprintln!("muse: the diary is open");

    // Fresh page with the top bar on launch. The bar's tap regions are fixed
    // (constant screen width), so capture them once for hit-testing taps.
    surf.fill_rect(0, 0, surf.w, SCREEN_H, WHITE);
    let bar_hit = {
        let lbl = page_label(&nb, true);
        ui::draw_bar(&mut surf, &font, Some(&lbl))
    };
    disp.full_refresh(surf.w, surf.h);

    loop {
        if sigterm.load(Ordering::Relaxed) {
            break;
        }
        if let Some(ref mut t) = touch_dev {
            match t.drain() {
                touch::Gesture::Quit => {
                    eprintln!("muse: 5-finger quit");
                    break;
                }
                // Page flip — ONLY when idle (not mid-writing), so a resting
                // palm never triggers it. Swipe right = older, left = newer.
                touch::Gesture::PrevPage => {
                    let idle = matches!(state, State::Listening { .. }) && !pen_down && user_ink.is_empty();
                    if idle {
                        if live_snapshot.is_none() {
                            if !nb.is_empty() {
                                live_snapshot = Some(surf.copy_rect(0, 0, surf.w, SCREEN_H));
                                nb.go_to_last();
                                show_page(&mut surf, &disp, &font, &nb);
                            }
                        } else if nb.flip(-1) {
                            show_page(&mut surf, &disp, &font, &nb);
                        }
                    }
                }
                touch::Gesture::NextPage => {
                    // Forward swipe ONLY navigates newer while browsing history —
                    // it never CREATES a page. (The old "swipe forward on the live
                    // page makes a fresh blank page" was too easy to trigger by
                    // accident, fragmenting the conversation onto a new page even
                    // with space left. New pages now come only from filling the
                    // page while writing, or from ＋New.)
                    let idle = matches!(state, State::Listening { .. }) && !pen_down && user_ink.is_empty();
                    if idle && live_snapshot.is_some() {
                        if nb.flip(1) {
                            show_page(&mut surf, &disp, &font, &nb);
                        } else if let Some(snap) = live_snapshot.take() {
                            // Past the newest saved page → back to the live page.
                            surf.paste_rect(0, 0, surf.w, SCREEN_H, &snap);
                            let lbl = page_label(&nb, true);
                            ui::draw_bar(&mut surf, &font, Some(&lbl));
                            disp.full_refresh(surf.w, surf.h);
                        }
                    }
                }
                touch::Gesture::NewPage => {
                    // A long, DELIBERATE forward drag. While browsing it just goes
                    // newer (like a normal swipe); on the live page with content it
                    // turns to a fresh blank page in the same conversation. Because
                    // it needs a long drag, a settling hand can't trigger it.
                    let idle = matches!(state, State::Listening { .. }) && !pen_down && user_ink.is_empty();
                    if idle && live_snapshot.is_some() {
                        if nb.flip(1) {
                            show_page(&mut surf, &disp, &font, &nb);
                        } else if let Some(snap) = live_snapshot.take() {
                            surf.paste_rect(0, 0, surf.w, SCREEN_H, &snap);
                            let lbl = page_label(&nb, true);
                            ui::draw_bar(&mut surf, &font, Some(&lbl));
                            disp.full_refresh(surf.w, surf.h);
                        }
                    } else if idle && live_bottom > ui::CONTENT_TOP + 40 {
                        let page = surf.copy_rect(0, 0, surf.w, SCREEN_H);
                        nb.push(transcript::Kind::Reply, SCREEN_H as i32, page);
                        surf.fill_rect(0, 0, surf.w, SCREEN_H, WHITE);
                        nb.go_to_last();
                        let lbl = page_label(&nb, true);
                        ui::draw_bar(&mut surf, &font, Some(&lbl));
                        disp.full_refresh(surf.w, surf.h);
                        live_bottom = ui::CONTENT_TOP;
                    }
                }
                touch::Gesture::Tap(px, py) => {
                    let idle = matches!(state, State::Listening { .. }) && !pen_down && user_ink.is_empty();
                    let panel_w = ((surf.w as i32) * 3 / 4).min(1160);
                    if let Some(d) = drawer.take() {
                        // Drawer open: a chat row opens it; the pager controls
                        // page the list; a tap right of the panel closes it.
                        let row = if px < panel_w {
                            d.rows.iter().find(|(_, y0, y1)| py >= *y0 && py <= *y1).copied()
                        } else {
                            None
                        };
                        let in_prev = d.prev.map_or(false, |(y0, y1)| py >= y0 && py <= y1) && px < panel_w / 2;
                        let in_next = d.next.map_or(false, |(y0, y1)| py >= y0 && py <= y1) && px >= panel_w / 2 && px < panel_w;
                        if let Some((sid, _, _)) = row {
                            if px >= d.del_x {
                                // Tap on the row's "Delete" → forget that chat and
                                // stay in the drawer, redrawn without the row.
                                if let Some(ref mut s) = store {
                                    let n = s.delete_session(sid);
                                    eprintln!("muse: deleted chat {sid} ({n} turns)");
                                }
                                let sessions = store.as_ref().map(|s| s.sessions()).unwrap_or_default();
                                let mut d2 = ui::draw_drawer(&mut surf, &font, &sessions, drawer_page);
                                // If that emptied the last page, step back one.
                                if drawer_page > 0 && d2.rows.is_empty() {
                                    drawer_page -= 1;
                                    d2 = ui::draw_drawer(&mut surf, &font, &sessions, drawer_page);
                                }
                                disp.full_refresh(surf.w, surf.h);
                                drawer = Some(d2);
                            } else if let Some(ref s) = store {
                                let turns = s.session_turns(sid);
                                conv_start = sid;
                                // A different conversation invalidates any undo.
                                turn_cancel.store(true, Ordering::Relaxed);
                                pending_restore = None;
                                undo_turn = None;
                                nb = notebook::Notebook::new(SCREEN_H as i32, surf.w * surf.bpp());
                                live_bottom = reopen_session(&mut surf, &disp, &font, &mono, &mut nb, &turns);
                                if nb.leaf_count() > 0 {
                                    live_snapshot = Some(surf.copy_rect(0, 0, surf.w, SCREEN_H));
                                    nb.set_page(0);
                                    show_page(&mut surf, &disp, &font, &nb);
                                } else {
                                    live_snapshot = None;
                                }
                                eprintln!("muse: opened chat {sid}");
                            }
                        } else if in_prev || in_next {
                            // Page the chat list.
                            if in_prev {
                                drawer_page = drawer_page.saturating_sub(1);
                            } else {
                                drawer_page += 1;
                            }
                            let sessions = store.as_ref().map(|s| s.sessions()).unwrap_or_default();
                            let d2 = ui::draw_drawer(&mut surf, &font, &sessions, drawer_page);
                            disp.full_refresh(surf.w, surf.h);
                            drawer = Some(d2);
                        } else {
                            // Close: restore the page that was under the drawer,
                            // then drop its ~14 MB snapshot instead of holding it.
                            surf.paste_rect(0, 0, surf.w, SCREEN_H, &drawer_under);
                            drawer_under = Vec::new();
                            disp.full_refresh(surf.w, surf.h);
                        }
                    } else if matches!(state, State::Listening { .. })
                        && !pen_down
                        && bar_hit.hit_undo(px, py)
                    {
                        // Undo: first rub out the last handwritten stroke; once
                        // there's no in-progress ink, roll back the whole last
                        // exchange — the question AND the answer it produced.
                        if let Some(d) = user_ink.undo(&mut surf) {
                            let (x, y, w, h) = d.rect();
                            disp.update(x, y, w, h, false);
                        } else if let Some(cp) = undo_turn.take() {
                            // Drop the turn's overflow pages, restore the page as
                            // it was before the question, and forget it in memory.
                            turn_cancel.store(true, Ordering::Relaxed);
                            nb.truncate_leaves(cp.leaf_count);
                            surf.paste_rect(0, 0, surf.w, SCREEN_H, &cp.fb);
                            live_bottom = cp.live_bottom;
                            live_snapshot = None;
                            nb.go_to_last();
                            if cp.turn_id != 0 {
                                if let Some(ref mut s) = store {
                                    s.delete_entry(cp.turn_id);
                                }
                            }
                            let lbl = page_label(&nb, true);
                            ui::draw_bar(&mut surf, &font, Some(&lbl));
                            disp.full_refresh(surf.w, surf.h);
                            eprintln!("muse: undid last exchange");
                        }
                    } else if idle && bar_hit.hit_new(px, py) {
                        // ＋New: fresh conversation on a blank page (context resets).
                        conv_start = now_secs();
                        turn_cancel.store(true, Ordering::Relaxed);
                        pending_restore = None;
                        undo_turn = None;
                        nb = notebook::Notebook::new(SCREEN_H as i32, surf.w * surf.bpp());
                        live_snapshot = None;
                        live_bottom = ui::CONTENT_TOP;
                        surf.fill_rect(0, 0, surf.w, SCREEN_H, WHITE);
                        let lbl = page_label(&nb, true);
                        ui::draw_bar(&mut surf, &font, Some(&lbl));
                        disp.full_refresh(surf.w, surf.h);
                        eprintln!("muse: new conversation");
                    } else if idle && bar_hit.hit_menu(px, py) {
                        // Open the Chats drawer at the first page.
                        drawer_under = surf.copy_rect(0, 0, surf.w, SCREEN_H);
                        drawer_page = 0;
                        let sessions = store.as_ref().map(|s| s.sessions()).unwrap_or_default();
                        let d = ui::draw_drawer(&mut surf, &font, &sessions, drawer_page);
                        disp.full_refresh(surf.w, surf.h);
                        drawer = Some(d);
                    } else if idle && py >= SCREEN_H as i32 - ui::SCRUBBER_H && live_snapshot.is_some() {
                        // Tap the bottom scrubber → jump to that page proportionally.
                        let w = surf.w as i32;
                        let total = nb.leaf_count() as i32 + 1; // saved pages + live
                        let frac = (((px - 40).max(0) as f32) / ((w - 80).max(1) as f32)).clamp(0.0, 1.0);
                        let target = (frac * (total - 1) as f32).round() as i32;
                        if target >= nb.leaf_count() as i32 {
                            // Last page = the live page.
                            if let Some(snap) = live_snapshot.take() {
                                surf.paste_rect(0, 0, surf.w, SCREEN_H, &snap);
                                let lbl = page_label(&nb, true);
                                ui::draw_bar(&mut surf, &font, Some(&lbl));
                                disp.full_refresh(surf.w, surf.h);
                            }
                        } else {
                            nb.set_page(target);
                            show_page(&mut surf, &disp, &font, &nb);
                        }
                    } else if idle && py < ui::BAR_H && px > (surf.w as i32) / 3 && px < (surf.w as i32) * 2 / 3 {
                        // Tap the centered page number → toggle live ↔ first page.
                        if let Some(snap) = live_snapshot.take() {
                            // Browsing → back to the live page.
                            surf.paste_rect(0, 0, surf.w, SCREEN_H, &snap);
                            let lbl = page_label(&nb, true);
                            ui::draw_bar(&mut surf, &font, Some(&lbl));
                            disp.full_refresh(surf.w, surf.h);
                        } else if nb.leaf_count() > 0 {
                            // On the live page → jump to the first page.
                            live_snapshot = Some(surf.copy_rect(0, 0, surf.w, SCREEN_H));
                            nb.set_page(0);
                            show_page(&mut surf, &disp, &font, &nb);
                        }
                    }
                }
                touch::Gesture::None => {}
            }
        }

        // ---- power button: single press → sleep; double press → crispen ----
        if let Some(ref mut p) = power_dev {
            if p.drain_pressed() && Instant::now() >= power_grace {
                match power_press_at {
                    // Second press within the window → re-develop the whole panel
                    // (clears ghosting, brightens ink/colors) instead of sleeping,
                    // like a double-press on the stock tablet.
                    Some(t) if t.elapsed() < DOUBLE_PRESS => {
                        power_press_at = None;
                        eprintln!("muse: crispen (double-press)");
                        disp.color_refresh(surf.w, surf.h);
                    }
                    // First press → arm; we sleep only if no second press follows.
                    _ => power_press_at = Some(Instant::now()),
                }
            }
            // A lone press that outlived the double-press window → sleep now.
            let do_sleep = matches!(power_press_at, Some(t) if t.elapsed() >= DOUBLE_PRESS);
            if do_sleep {
                power_press_at = None;
                eprintln!("muse: sleeping (power button)");
                let saved = help::show_sleep(&mut surf, &font);
                disp.full_refresh(surf.w, surf.h);
                // Let the flashing refresh finish before the panel loses power.
                std::thread::sleep(Duration::from_millis(800));
                // Suspend, and confirm via the kernel's success counter. The
                // EPD regulator refuses to sleep while its post-update vpdd
                // timer (≤30s) runs — the whole suspend aborts with "Some
                // devices failed to suspend" — so retry until it sticks.
                let count0 = power::suspend_count();
                let mut attempts = 0;
                'sleeping: loop {
                    if p.grabbed {
                        let _ = std::process::Command::new("systemctl").arg("suspend").status();
                    }
                    attempts += 1;
                    let t0 = Instant::now();
                    while t0.elapsed() < Duration::from_secs(6) {
                        std::thread::sleep(Duration::from_millis(400));
                        if power::suspend_count() > count0 {
                            break 'sleeping;
                        }
                        // A press while we're STILL trying to suspend (the EPD
                        // discharge timer can hold suspend off for ~30s) means
                        // "never mind" — wake straight back to the page rather
                        // than making the user wait out the timer to re-press.
                        if p.drain_pressed() {
                            eprintln!("muse: sleep cancelled by second press");
                            break 'sleeping;
                        }
                    }
                    if attempts >= 8 {
                        eprintln!("muse: suspend never happened ({attempts} tries); waking the page");
                        break;
                    }
                    eprintln!("muse: suspend aborted (EPD discharge timer), retrying");
                }
                eprintln!("muse: waking");
                help::restore_sleep(&mut surf, &saved);
                disp.full_refresh(surf.w, surf.h);
                power::wifi_heal();
                // Discard input that queued while asleep — stale pen events
                // would otherwise replay as phantom ink on the restored page.
                if let Some(ref mut pd) = pen_dev {
                    let _ = pd.drain();
                }
                if let Some(ref mut td) = touch_dev {
                    let _ = td.drain();
                }
                p.drain_pressed();
                power_grace = Instant::now() + Duration::from_secs(3);
            }
        }

        // ---- raw pen (preferred path) ----
        if let Some(ref mut pdev) = pen_dev {
            for s in pdev.drain() {
                let writing = s.touching && s.pressure > 40;
                stylus_on = writing;
                stylus_tapped |= writing;
                if !writing {
                    if pen_down {
                        pen_down = false;
                        user_ink.pen_up();
                        if let State::Listening { ref mut last_pen } = state {
                            *last_pen = Some(Instant::now());
                        }
                    }
                    continue;
                }
                match state {
                    State::Listening { ref mut last_pen } => {
                        if !pen_down {
                            start_new_writing(
                                &mut surf, &disp, &font, &mut nb, &mut live_snapshot,
                                &mut live_bottom,
                            );
                            // First stroke of a fresh question → snapshot the
                            // clean page so the whole turn can be undone later.
                            if user_ink.is_empty() {
                                pending_restore = Some(TurnCheckpoint {
                                    fb: surf.copy_rect(0, 0, surf.w, SCREEN_H),
                                    leaf_count: nb.leaf_count(),
                                    live_bottom,
                                    turn_id: 0,
                                });
                            }
                        }
                        pen_down = true;
                        let d = match s.tool {
                            pen::Tool::Pen => {
                                let r = pen_radius(s.pressure, pen::MAX_PRESSURE, pen_min, pen_max);
                                user_ink.pen_point(&mut surf, s.x, s.y, r)
                            }
                            pen::Tool::Eraser => user_ink.erase_point(&mut surf, s.x, s.y, 22),
                        };
                        if !d.is_empty() {
                            ink_dirty.add(d.x0, d.y0, 0);
                            ink_dirty.add(d.x1, d.y1, 0);
                        }
                        *last_pen = Some(Instant::now());
                    }
                    State::Lingering { region, .. } => {
                        state = State::FadingReply { stage: 0, next: Instant::now(), region };
                    }
                    _ => {}
                }
            }
        }

        // ---- window-system events (qtfb close detection + pen fallback) ----
        let events = match disp.pump() {
            Ok(v) => v,
            Err(_) => break, // qtfb window closed
        };
        for ev in events {
            if pen_dev.is_some() {
                continue;
            }
            match ev.input_type {
                qtfb::INPUT_PEN_PRESS | qtfb::INPUT_PEN_UPDATE => {
                    stylus_on = true;
                    stylus_tapped = true;
                    if let State::Listening { ref mut last_pen } = state {
                        if !pen_down {
                            start_new_writing(
                                &mut surf, &disp, &font, &mut nb, &mut live_snapshot,
                                &mut live_bottom,
                            );
                            if user_ink.is_empty() {
                                pending_restore = Some(TurnCheckpoint {
                                    fb: surf.copy_rect(0, 0, surf.w, SCREEN_H),
                                    leaf_count: nb.leaf_count(),
                                    live_bottom,
                                    turn_id: 0,
                                });
                            }
                        }
                        pen_down = true;
                        let r = pen_radius(ev.d, 100, pen_min, pen_max);
                        let d = user_ink.pen_point(&mut surf, ev.x, ev.y, r);
                        if !d.is_empty() {
                            ink_dirty.add(d.x0, d.y0, 0);
                            ink_dirty.add(d.x1, d.y1, 0);
                        }
                        *last_pen = Some(Instant::now());
                    } else if let State::Lingering { region, .. } = state {
                        state = State::FadingReply { stage: 0, next: Instant::now(), region };
                    }
                }
                qtfb::INPUT_PEN_RELEASE => {
                    stylus_on = false;
                    if pen_down {
                        pen_down = false;
                        user_ink.pen_up();
                        if let State::Listening { ref mut last_pen } = state {
                            *last_pen = Some(Instant::now());
                        }
                    }
                }
                _ => {}
            }
        }

        // ---- coalesced ink flush ----
        if !ink_dirty.is_empty() && last_flush.elapsed() >= flush_every {
            let (x, y, w, h) = ink_dirty.rect();
            disp.update(x, y, w, h, true);
            ink_dirty = BBox::empty();
            last_flush = Instant::now();
        }

        // ---- state machine ----
        state = match state {
            State::Listening { last_pen } => match last_pen {
                Some(t) if !pen_down && t.elapsed() >= idle_commit && !user_ink.is_empty() => {
                    if region_all_white(&surf, user_ink.bbox) {
                        // Everything was erased before the pause: nothing to
                        // commit (and no phantom "?" from erased strokes).
                        user_ink.clear();
                        State::Listening { last_pen: None }
                    } else if help::looks_like_question_mark(user_ink.stroke_list()) {
                        // Absorb the "?" and open the guide instead of asking.
                        let (qx, qy, qw, qh) = user_ink.bbox.rect();
                        surf.fill_rect(qx as usize, qy as usize, qw as usize, qh as usize, WHITE);
                        disp.update(qx, qy, qw, qh, false);
                        user_ink.clear();
                        let panel = help::show(&mut surf, &font, takeover);
                        let (px, py, pw, ph) = panel.region.rect();
                        disp.update(px, py, pw, ph, false);
                        eprintln!("muse: guide shown");
                        State::Help { panel: Some(panel), until: Instant::now() + Duration::from_secs(45) }
                    } else if oracle.is_none() {
                        // No spirit at all: don't eat ink that nothing will
                        // answer — leave the writing and put the reason below.
                        let y = (user_ink.bbox.y1 + 90).min(SCREEN_H as i32 - 400);
                        let plan = plan_reply(&font, &oracle_excuse("no oracle"), Some(y));
                        State::Replying { plan, next: Instant::now(), rx: None }
                    } else if let Err(e) = user_ink.to_png(&surf, PNG_PATH) {
                        // Rasterize failed → abort with an excuse rather than
                        // asking the model about a stale/previous page image.
                        eprintln!("muse: rasterize failed: {e}");
                        let y = (user_ink.bbox.y1 + 90).min(SCREEN_H as i32 - 400);
                        let plan = plan_reply(&font, &oracle_excuse("couldn't read the page"), Some(y));
                        State::Replying { plan, next: Instant::now(), rx: None }
                    } else {
                        // Remember this page: strokes now (they're cleared
                        // after the drink), transcript/reply as they stream.
                        turn_id = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        turn_strokes = user_ink.stroke_list().to_vec();
                        turn_reply.clear();
                        turn_transcript = None;
                        turn_failed = false;
                        turn_retries = 0;
                        turn_cancel = Arc::new(AtomicBool::new(false));
                        // Ask NOW: the model streams while the diary drinks the
                        // ink, hiding most of the reply latency in the animation.
                        let (tx, rx) = mpsc::channel();
                        if let Some(ref o) = oracle {
                            o.ask(PNG_PATH, &build_ctx(&store, conv_start), tx, Arc::clone(&turn_cancel));
                        }
                        // The page image is kept on disk (overwritten next turn)
                        // so an auto-retry after a transient failure can re-send
                        // it; it's removed once the turn finally completes.
                        // Notebook: KEEP the writing on screen (no drink/erase).
                        // The reply goes just below the writing, in place.
                        reply_y0 = (user_ink.bbox.y1 + 48).min(SCREEN_H as i32 - 200);
                        user_ink.clear(); // strokes already saved to turn_strokes
                        reveal_q.clear();
                        reveal_y = reply_y0;
                        revealed_blocks = 0;
                        reveal_next = Instant::now();
                        reveal_color = false;
                        turn_first_page = nb.leaf_count();
                        State::Thinking { rx, pulse: Instant::now(), blot_on: false, since: Instant::now() }
                    }
                }
                _ => State::Listening { last_pen },
            },

            State::Drinking { stage, next, region, rx } => {
                let stages = fade_stages(14);
                if Instant::now() >= next {
                    ink::dissolve_pass(&mut surf, region, stage, stages);
                    let (x, y, w, h) = region.rect();
                    disp.update(x, y, w, h, true);
                    if stage + 1 >= stages {
                        user_ink.clear();
                        State::Thinking { rx, pulse: Instant::now(), blot_on: false, since: Instant::now() }
                    } else {
                        State::Drinking { stage: stage + 1, next: Instant::now() + Duration::from_millis(70), region, rx }
                    }
                } else {
                    State::Drinking { stage, next, region, rx }
                }
            }

            State::Thinking { mut rx, pulse, blot_on, mut since } => {
                // Stream: accumulate chunks, lay out each reply block the moment
                // it's finished, and ink the queued lines at the streaming pace —
                // so the answer appears progressively as the model generates it.
                let mut complete = false;
                loop {
                    match rx.try_recv() {
                        Ok(Ok(Event::Ink(t))) => {
                            turn_reply.push_str(&t);
                            // Activity → reset patience. ORACLE_PATIENCE is now an
                            // INACTIVITY timeout, so a long thinking-model reply
                            // that keeps streaming is never cut off mid-answer.
                            since = Instant::now();
                        }
                        Ok(Ok(Event::Transcript(t))) => turn_transcript = Some(t),
                        Ok(Ok(Event::Show(_))) => {}
                        Ok(Err(e)) => {
                            eprintln!("muse: oracle failed: {e}");
                            // Nothing inked yet + retries left → silently re-send
                            // the same page on a fresh stream, riding over a
                            // transient network/upstream blip. The thinking dot
                            // keeps pulsing, so the wait looks seamless. Only give
                            // up (show the excuse) once retries are exhausted.
                            if turn_reply.trim().is_empty() && turn_retries < MAX_TURN_RETRIES {
                                turn_retries += 1;
                                eprintln!("muse: auto-retry {turn_retries}/{MAX_TURN_RETRIES}");
                                let (tx2, rx2) = mpsc::channel();
                                if let Some(ref o) = oracle {
                                    o.ask(PNG_PATH, &build_ctx(&store, conv_start), tx2, Arc::clone(&turn_cancel));
                                }
                                rx = rx2;
                                since = Instant::now();
                                continue;
                            }
                            turn_failed = true;
                            if turn_reply.trim().is_empty() {
                                turn_reply = oracle_excuse(&e);
                            }
                            complete = true;
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                        Err(mpsc::TryRecvError::Disconnected) => {
                            // Stream ended with nothing inked → a silent failure;
                            // retry it exactly like an explicit error. With any
                            // content, this is the normal end-of-reply.
                            if turn_reply.trim().is_empty() && turn_retries < MAX_TURN_RETRIES {
                                turn_retries += 1;
                                eprintln!("muse: auto-retry {turn_retries}/{MAX_TURN_RETRIES} (silent)");
                                let (tx2, rx2) = mpsc::channel();
                                if let Some(ref o) = oracle {
                                    o.ask(PNG_PATH, &build_ctx(&store, conv_start), tx2, Arc::clone(&turn_cancel));
                                }
                                rx = rx2;
                                since = Instant::now();
                                continue;
                            }
                            complete = true;
                            break;
                        }
                    }
                }
                if !complete && since.elapsed() >= ORACLE_PATIENCE {
                    eprintln!("muse: oracle timed out after {}s", ORACLE_PATIENCE.as_secs());
                    turn_failed = true;
                    if turn_reply.trim().is_empty() {
                        turn_reply = oracle_excuse("timed out");
                    }
                    complete = true;
                }
                if complete && turn_reply.trim().is_empty() && !turn_failed {
                    turn_reply = "…".to_string();
                }

                // Lay out newly-finished blocks. While still streaming, hold the
                // LAST block back (it may still grow / a code fence may close);
                // once complete, lay out everything.
                let blocks = markdown::parse(turn_reply.trim());
                let stable = if complete { blocks.len() } else { blocks.len().saturating_sub(1) };
                let max_w = SCREEN_W as i32 - 2 * MARGIN_X;
                while revealed_blocks < stable {
                    let mut ls = typeset::layout(
                        &blocks[revealed_blocks..revealed_blocks + 1],
                        &font, &mono, reply_px(), MARGIN_X, max_w,
                    );
                    reveal_q.append(&mut ls);
                    revealed_blocks += 1;
                }

                // Ink queued lines at the streaming pace (0 ms = all at once).
                let ms = stream_ms();
                if !reveal_q.is_empty() && Instant::now() >= reveal_next {
                    // First ink clears the thinking dot.
                    surf.fill_rect(
                        (SCREEN_W / 2).saturating_sub(12),
                        (reply_y0 as usize).saturating_sub(12),
                        24, 24, WHITE,
                    );
                    let batch = if ms == 0 { reveal_q.len() } else { 1 };
                    for _ in 0..batch {
                        if reveal_q.is_empty() {
                            break;
                        }
                        let tl = reveal_q.remove(0);
                        reveal_y += tl.top_gap;
                        if reveal_y + tl.height() > SCREEN_H as i32 - PAGE_FULL_MARGIN {
                            // Page full: save it and continue on a fresh one. We
                            // do NOT refresh the panel — overflow pages are built
                            // silently in the framebuffer so the reader stays on
                            // the first page (their question) and never watches
                            // the answer flip through pages being written.
                            let page = surf.copy_rect(0, 0, surf.w, SCREEN_H);
                            nb.push(transcript::Kind::Reply, SCREEN_H as i32, page);
                            surf.fill_rect(0, 0, surf.w, SCREEN_H, WHITE);
                            let lbl = page_label(&nb, true);
                            ui::draw_bar(&mut surf, &font, Some(&lbl));
                            reveal_y = ui::CONTENT_TOP;
                        }
                        typeset::draw_line(&mut surf, &tl, reveal_y, &font);
                        if tl.heading || tl.code || tl.tile.is_some() || !tl.tokens.is_empty() {
                            reveal_color = true; // this reply has color to commit
                        }
                        // Only paint to the panel while we're still on the
                        // reader's first page; overflow pages stay off-screen.
                        if nb.leaf_count() == turn_first_page {
                            let uw = tl.width() + 16; // include the code rule / tile
                            disp.update((tl.x - 12).max(0), reveal_y, uw, tl.height(), true);
                        }
                        reveal_y += tl.step();
                    }
                    reveal_next = Instant::now() + Duration::from_millis(ms.max(1));
                }

                if complete && revealed_blocks >= blocks.len() && reveal_q.is_empty() {
                    // Done streaming and revealing: save the turn; the answer
                    // stays on the page (smooth continuation — no wipe).
                    if !turn_failed && turn_reply.trim() != "…" {
                        if let Some(ref mut s) = store {
                            s.append(
                                turn_id,
                                conv_start,
                                turn_transcript.as_deref().unwrap_or(""),
                                turn_reply.trim(),
                                &turn_strokes,
                            );
                        }
                    }
                    turn_strokes = Vec::new();
                    // This exchange is now the undo point: pair the pre-question
                    // snapshot with the saved turn id so Undo can roll back the
                    // whole question + answer.
                    if let Some(mut cp) = pending_restore.take() {
                        cp.turn_id = turn_id;
                        undo_turn = Some(cp);
                    }
                    // Turn is finished for good — drop the page image kept for retries.
                    if std::env::var_os("MUSE_KEEP_PAGE").is_none() {
                        let _ = std::fs::remove_file(PNG_PATH);
                    }
                    live_bottom = reveal_y.max(reply_y0);
                    // The answer stays put (true continuation). Whether the NEXT
                    // stroke turns the page is decided later, at pen-down, from
                    // this live_bottom (see start_new_writing) — no stale latch.
                    // If the answer spanned multiple pages, snap back to its
                    // FIRST page (your question + the start of the answer) so you
                    // read top-to-bottom. The last (partial) page becomes the
                    // live page — swipe forward past the answer to return to it.
                    if nb.leaf_count() > turn_first_page {
                        live_snapshot = Some(surf.copy_rect(0, 0, surf.w, SCREEN_H));
                        nb.set_page(turn_first_page as i32);
                        show_page(&mut surf, &disp, &font, &nb);
                    }
                    // Develop the real colors: a single slow color swap over the
                    // page now on screen (headings blue, code syntax-colored).
                    // The fast streaming pass left them as grays; this reveals them.
                    if reveal_color {
                        disp.color_refresh(surf.w, surf.h);
                    }
                    State::Listening { last_pen: None }
                } else if reveal_y == reply_y0 && reveal_q.is_empty() && pulse.elapsed() >= Duration::from_millis(500) {
                    // Nothing inked yet: pulse the thinking dot.
                    let (cx, cy) = (SCREEN_W as i32 / 2, reply_y0 + 8);
                    if blot_on {
                        surf.fill_rect((cx as usize).saturating_sub(10), (cy as usize).saturating_sub(10), 20, 20, WHITE);
                    } else {
                        surf.stamp(cx, cy, 7, BLACK);
                    }
                    disp.update(cx - 12, cy - 12, 24, 24, true);
                    State::Thinking { rx, pulse: Instant::now(), blot_on: !blot_on, since }
                } else {
                    State::Thinking { rx, pulse, blot_on, since }
                }
            }

            State::Revealing { lines, mut idx, mut y, next } => {
                if Instant::now() < next {
                    State::Revealing { lines, idx, y, next }
                } else if idx >= lines.len() {
                    // Done: the answer stays on the page (smooth continuation).
                    // The next-stroke page-turn is decided at pen-down from
                    // live_bottom (see start_new_writing) — no stale latch.
                    live_bottom = y;
                    turn_strokes = Vec::new();
                    State::Listening { last_pen: None }
                } else {
                    // Reveal one line (or all at once when the delay is 0).
                    let ms = stream_ms();
                    let batch = if ms == 0 { lines.len() } else { 1 };
                    for _ in 0..batch {
                        if idx >= lines.len() {
                            break;
                        }
                        let tl = &lines[idx];
                        y += tl.top_gap;
                        if y + tl.line.height as i32 > SCREEN_H as i32 - PAGE_FULL_MARGIN {
                            // Page full mid-reveal: save it, continue on a fresh page.
                            let page = surf.copy_rect(0, 0, surf.w, SCREEN_H);
                            nb.push(transcript::Kind::Reply, SCREEN_H as i32, page);
                            surf.fill_rect(0, 0, surf.w, SCREEN_H, WHITE);
                            disp.full_refresh(surf.w, surf.h);
                            y = 60;
                        }
                        typeset::blit(&mut surf, &tl.line, tl.x, y, BLACK, false);
                        disp.update(tl.x, y, tl.line.width as i32, tl.line.height as i32, true);
                        y += typeset::advance(&tl.line);
                        idx += 1;
                    }
                    State::Revealing { lines, idx, y, next: Instant::now() + Duration::from_millis(ms) }
                }
            }

            State::Replying { mut plan, next, mut rx } => {
                // More of the reply may still be streaming in: append each
                // new chunk below what is already planned, mid-animation.
                if let Some(ref r) = rx {
                    let drop_rx = match r.try_recv() {
                        Ok(Ok(Event::Ink(more))) => {
                            if plan.next_y > SCREEN_H as i32 - 200 {
                                // The page is full: let the rest go unwritten
                                // rather than inking below the visible page.
                                eprintln!("muse: reply reached the page bottom; trailing text dropped");
                                true
                            } else {
                                turn_reply.push_str(" ");
                                turn_reply.push_str(&more);
                                append_reply(&font, &mut plan, &more);
                                false
                            }
                        }
                        Ok(Ok(Event::Transcript(t))) => {
                            turn_transcript = Some(t);
                            false // the disconnect is still coming
                        }
                        Ok(Ok(Event::Show(_))) => {
                            eprintln!("muse: conjuring directive mid-reply ignored");
                            false
                        }
                        Ok(Err(e)) => {
                            eprintln!("muse: oracle failed mid-reply: {e}");
                            turn_failed = true;
                            true
                        }
                        Err(mpsc::TryRecvError::Disconnected) => true,
                        Err(mpsc::TryRecvError::Empty) => false,
                    };
                    if drop_rx {
                        rx = None;
                    }
                }
                if Instant::now() >= next {
                    let mut dirty = BBox::empty();
                    let mut budget = 26;
                    while budget > 0 && plan.stroke_i < plan.strokes.len() {
                        let stroke = &plan.strokes[plan.stroke_i];
                        if plan.point_i >= stroke.len() {
                            plan.stroke_i += 1;
                            plan.point_i = 0;
                            continue;
                        }
                        let (x, y) = stroke[plan.point_i];
                        if plan.point_i > 0 {
                            let (px, py) = stroke[plan.point_i - 1];
                            surf.brush_line(px, py, x, y, 2, BLACK);
                        } else {
                            surf.stamp(x, y, 2, BLACK);
                        }
                        dirty.add(x, y, 4);
                        plan.point_i += 1;
                        budget -= 1;
                    }
                    if !dirty.is_empty() {
                        let (x, y, w, h) = dirty.rect();
                        disp.update(x, y, w, h, true);
                    }
                    if plan.stroke_i >= plan.strokes.len() && rx.is_none() {
                        // The turn is complete: the diary remembers it.
                        if !turn_failed && !turn_reply.is_empty() {
                            if let Some(ref mut s) = store {
                                s.append(
                                    turn_id,
                                    conv_start,
                                    turn_transcript.as_deref().unwrap_or(""),
                                    turn_reply.trim(),
                                    &turn_strokes,
                                );
                            }
                        }
                        turn_strokes = Vec::new();
                        // Release the pre-question snapshot (so its ~14 MB isn't
                        // leaked) and make this exchange undoable like the streamed
                        // path. turn_id = 0: the excuse path saved nothing to
                        // memory, so Undo just rolls back the page, not a record.
                        if let Some(mut cp) = pending_restore.take() {
                            cp.turn_id = 0;
                            undo_turn = Some(cp);
                        }
                        // The excuse/answer stays in place. Whether the NEXT stroke
                        // turns the page is decided later at pen-down from this
                        // live_bottom (start_new_writing, 80px margin) — exactly
                        // like the streamed path. NO eager turn here: the old
                        // `> SCREEN_H - 500` version created a fresh page at
                        // completion, stranding up to 500px of usable space.
                        live_bottom = (plan.region.y1 + 40).min(SCREEN_H as i32);
                        State::Listening { last_pen: None }
                    } else {
                        State::Replying { plan, next: Instant::now() + Duration::from_millis(14), rx }
                    }
                } else {
                    State::Replying { plan, next, rx }
                }
            }

            State::Lingering { until, region } => {
                if Instant::now() >= until {
                    State::FadingReply { stage: 0, next: Instant::now(), region }
                } else {
                    State::Lingering { until, region }
                }
            }

            State::Help { panel, until } => match panel {
                Some(p) => {
                    if stylus_tapped || Instant::now() >= until {
                        let region = p.dismiss(&mut surf);
                        let (x, y, w, h) = region.rect();
                        disp.update(x, y, w, h, false);
                        eprintln!("muse: guide dismissed");
                        State::Help { panel: None, until }
                    } else {
                        State::Help { panel: Some(p), until }
                    }
                }
                // Dismissed: swallow the closing touch, listen again on pen-up.
                None if stylus_on => State::Help { panel: None, until },
                None => State::Listening { last_pen: None },
            },

            State::Conjuring { mut plan, next, saved } => {
                if stylus_tapped {
                    // The writer interrupts: today's page returns at once.
                    surf.paste_rect(0, 0, SCREEN_W, SCREEN_H, &saved);
                    disp.full_refresh(surf.w, surf.h);
                    State::MemoryShown { saved: None, until: Instant::now(), region: plan.region }
                } else if Instant::now() >= next {
                    // The memory pours back faster than Tom writes: it is
                    // remembered, not composed.
                    let mut dirty = BBox::empty();
                    let mut budget = 48;
                    while budget > 0 && plan.stroke_i < plan.strokes.len() {
                        let stroke = &plan.strokes[plan.stroke_i];
                        if plan.point_i >= stroke.len() {
                            plan.stroke_i += 1;
                            plan.point_i = 0;
                            continue;
                        }
                        let (x, y, r) = stroke[plan.point_i];
                        if plan.point_i > 0 {
                            let (px, py, pr) = stroke[plan.point_i - 1];
                            surf.brush_line(px, py, x, y, r.min(pr + 1), FADED);
                        } else {
                            surf.stamp(x, y, r, FADED);
                        }
                        dirty.add(x, y, r + 2);
                        plan.point_i += 1;
                        budget -= 1;
                    }
                    if !dirty.is_empty() {
                        let (x, y, w, h) = dirty.rect();
                        disp.update(x, y, w, h, true);
                    }
                    if plan.stroke_i >= plan.strokes.len() {
                        let region = plan.region;
                        State::MemoryShown {
                            saved: Some(saved),
                            until: Instant::now() + Duration::from_secs(120),
                            region,
                        }
                    } else {
                        State::Conjuring { plan, next: Instant::now() + Duration::from_millis(10), saved }
                    }
                } else {
                    State::Conjuring { plan, next, saved }
                }
            }

            State::MemoryShown { saved, until, region } => match saved {
                Some(s) => {
                    if stylus_tapped || Instant::now() >= until {
                        // The paper swallows its memory; today's page returns.
                        surf.paste_rect(0, 0, SCREEN_W, SCREEN_H, &s);
                        disp.full_refresh(surf.w, surf.h);
                        eprintln!("muse: memory dismissed");
                        State::MemoryShown { saved: None, until, region }
                    } else {
                        State::MemoryShown { saved: Some(s), until, region }
                    }
                }
                // Dismissed: swallow the closing touch, listen again on pen-up.
                None if stylus_on => State::MemoryShown { saved: None, until, region },
                None => State::Listening { last_pen: None },
            },

            State::FadingReply { stage, next, region } => {
                let stages = fade_stages(10);
                if Instant::now() >= next {
                    ink::dissolve_pass(&mut surf, region, stage, stages);
                    let (x, y, w, h) = region.rect();
                    disp.update(x, y, w, h, true);
                    if stage + 1 >= stages {
                        disp.full_refresh(surf.w, surf.h);
                        State::Listening { last_pen: None }
                    } else {
                        State::FadingReply { stage: stage + 1, next: Instant::now() + Duration::from_millis(80), region }
                    }
                } else {
                    State::FadingReply { stage, next, region }
                }
            }
        };

        stylus_tapped = false;
        // Back off the poll rate when fully idle (no writing, no animation) to
        // save battery on this e-ink device; stay snappy while inking/streaming.
        let idle_now = matches!(state, State::Listening { .. }) && !pen_down && user_ink.is_empty();
        std::thread::sleep(Duration::from_millis(if idle_now { 12 } else { 2 }));
    }

    eprintln!("muse: the diary closes");
    disp.terminate();
    Ok(())
}

/// True if the region no longer holds any dark pixels (fully erased).
fn region_all_white(surf: &Surface, region: BBox) -> bool {
    if region.is_empty() {
        return true;
    }
    for y in region.y0..=region.y1 {
        for x in region.x0..=region.x1 {
            if surf.luma(x, y) < 200 {
                return false;
            }
        }
    }
    true
}

/// What Tom writes when the spirit cannot answer: short, in a diary's voice,
/// but specific enough to act on. The raw error still goes to stderr.
fn oracle_excuse(e: &str) -> String {
    if e.contains("no oracle") {
        "No model configured yet. Add an API key with `remagic config muse`, then reopen Muse.".into()
    } else if e.starts_with("http 401") || e.starts_with("http 403") {
        "The model refused the API key. Check it with `remagic config muse`.".into()
    } else if e.starts_with("http ") {
        let code = e.split(':').next().unwrap_or("an error");
        format!("The model rejected the request ({code}). Check the model name and endpoint in your settings.")
    } else if e.contains("request failed") || e.contains("timed out") {
        "Couldn't reach the model — is the tablet on Wi-Fi?".into()
    } else if e.contains("empty reply") {
        "The model read your words but said nothing. Write again.".into()
    } else {
        "Something went wrong reaching the model. Write again.".into()
    }
}

/// Called at the first pen stroke of a new turn. Restores the live page if the
/// reader had flipped back through history, then — only if the live page is
/// genuinely full — saves it to the notebook and clears to a fresh page.
/// Otherwise does nothing, so turns simply stack down the page (smooth).
fn start_new_writing(
    surf: &mut Surface,
    disp: &display::Display,
    font: &FontRef,
    nb: &mut notebook::Notebook,
    live_snapshot: &mut Option<Vec<u8>>,
    live_bottom: &mut i32,
) {
    if let Some(snap) = live_snapshot.take() {
        // Return from flipping history to the live writing page, exactly as it was.
        surf.paste_rect(0, 0, surf.w, SCREEN_H, &snap);
        let lbl = page_label(nb, true);
        ui::draw_bar(surf, font, Some(&lbl));
        disp.full_refresh(surf.w, surf.h);
    }
    // Decide whether to turn the page HERE, from the live page's real content
    // bottom — not a latch set earlier (which went stale while you read and
    // fired even with room left). Only turn when there's genuinely no room for
    // another line; otherwise the stroke continues on the current page.
    if *live_bottom > SCREEN_H as i32 - PAGE_FULL_MARGIN {
        let page = surf.copy_rect(0, 0, surf.w, SCREEN_H);
        nb.push(transcript::Kind::Reply, SCREEN_H as i32, page);
        surf.fill_rect(0, 0, surf.w, SCREEN_H, WHITE);
        nb.go_to_last();
        let lbl = page_label(nb, true);
        ui::draw_bar(surf, font, Some(&lbl));
        disp.full_refresh(surf.w, surf.h);
        *live_bottom = ui::CONTENT_TOP;
    }
}

/// The "current / total" page label. The live writing page is always the last
/// page beyond the saved ones, so total = saved pages + 1; on the live page the
/// current page IS that last one.
fn page_label(nb: &notebook::Notebook, on_live: bool) -> String {
    let total = nb.leaf_count() + 1;
    let cur = if on_live { total } else { nb.page() as usize + 1 };
    format!("{cur} / {total}")
}

/// Render the notebook's current (saved) page with the top bar + page indicator,
/// then refresh. Used whenever the reader flips or the view snaps to a page.
fn show_page(surf: &mut Surface, disp: &display::Display, font: &FontRef, nb: &notebook::Notebook) {
    nb.render_current(surf);
    let lbl = page_label(nb, false);
    ui::draw_bar(surf, font, Some(&lbl));
    // While browsing, a bottom scrubber lets you jump to any page with one tap.
    ui::draw_scrubber(surf, font, nb.page() + 1, nb.leaf_count() as i32 + 1);
    disp.full_refresh(surf.w, surf.h);
}

/// Off-device end-to-end test: lay out a whole Markdown reply (prose + ```draw
/// tiles) through the real pipeline onto one page-sized RGB32 buffer and write
/// it out as a color PNG. Overflow is clipped to a single page — this is a
/// visual smoke test of layout + diagram tiles, not the paging logic.
fn render_markdown_png(md: &str, prose: &FontRef, mono: &FontRef, path: &str) -> std::io::Result<()> {
    let w = SCREEN_W;
    let max_w = SCREEN_W as i32 - 2 * MARGIN_X;
    let lines = typeset::layout(&markdown::parse(md.trim()), prose, mono, reply_px(), MARGIN_X, max_w);
    // Size the canvas to the WHOLE reply (the device paginates; here we render
    // one tall image) so multi-figure/table replies show every visual — never
    // clipped to a single page, which would hide a second diagram or table.
    let mut total = ui::CONTENT_TOP;
    for tl in &lines {
        total += tl.top_gap + tl.step();
    }
    let h = ((total + 80).max(SCREEN_H as i32) as usize).min(20000);
    let mut buf = vec![0xFFu8; w * h * 4]; // white RGB32 (B,G,R,0xFF)
    let ptr = buf.as_mut_ptr();
    let mut surf = surface::Surface::new(ptr, buf.len(), w, h, w * 4, surface::PixFmt::Rgb32);
    let mut y = ui::CONTENT_TOP;
    for tl in &lines {
        y += tl.top_gap;
        typeset::draw_line(&mut surf, tl, y, prose);
        y += tl.step();
    }
    let mut rgb = vec![0u8; w * h * 3];
    for i in 0..w * h {
        rgb[i * 3] = buf[i * 4 + 2]; // R
        rgb[i * 3 + 1] = buf[i * 4 + 1]; // G
        rgb[i * 3 + 2] = buf[i * 4]; // B
    }
    let f = std::fs::File::create(path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(f), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()
        .and_then(|mut wr| wr.write_image_data(&rgb))
        .map_err(std::io::Error::other)
}

/// Re-render a saved conversation into the notebook: each turn as the question
/// (bold heading) followed by the reply, flowing across pages. Fills `nb` with
/// the pages and leaves the last page on screen. Returns the final content y.
fn reopen_session(
    surf: &mut Surface,
    disp: &display::Display,
    font: &FontRef,
    mono: &FontRef,
    nb: &mut notebook::Notebook,
    turns: &[(String, String)],
) -> i32 {
    surf.fill_rect(0, 0, surf.w, SCREEN_H, WHITE);
    {
        let lbl = page_label(nb, true);
        ui::draw_bar(surf, font, Some(&lbl));
    }
    let max_w = SCREEN_W as i32 - 2 * MARGIN_X;
    let bottom = SCREEN_H as i32 - 40;
    let mut y = ui::CONTENT_TOP;
    // The reader's own words get a distinct "ink" color + a drawn pencil marker
    // in the left gutter, so it's clear which turns are theirs vs Muse's.
    let you = {
        let t = crate::theme::theme();
        t.on(t.you)
    };
    for (q, reply) in turns {
        let q_lines = typeset::speaker_line(font, q.trim(), reply_px(), MARGIN_X, max_w, 0);
        let r_lines = typeset::layout(&markdown::parse(reply.trim()), font, mono, reply_px(), MARGIN_X, max_w);
        for (i, tl) in q_lines.iter().enumerate() {
            y += tl.top_gap;
            if y + tl.line.height as i32 > bottom {
                let page = surf.copy_rect(0, 0, surf.w, SCREEN_H);
                nb.push(transcript::Kind::Reply, SCREEN_H as i32, page);
                surf.fill_rect(0, 0, surf.w, SCREEN_H, WHITE);
                let lbl = page_label(nb, true);
                ui::draw_bar(surf, font, Some(&lbl));
                y = ui::CONTENT_TOP;
            }
            if i == 0 {
                // Pencil marker beside the question's first line (left gutter).
                ui::draw_pencil(surf, 44, y, (tl.line.height as i32).min(60), you);
            }
            typeset::draw_line(surf, tl, y, font);
            y += tl.step();
        }
        for tl in &r_lines {
            y += tl.top_gap;
            if y + tl.height() > bottom {
                let page = surf.copy_rect(0, 0, surf.w, SCREEN_H);
                nb.push(transcript::Kind::Reply, SCREEN_H as i32, page);
                surf.fill_rect(0, 0, surf.w, SCREEN_H, WHITE);
                let lbl = page_label(nb, true);
                ui::draw_bar(surf, font, Some(&lbl));
                y = ui::CONTENT_TOP;
            }
            typeset::draw_line(surf, tl, y, font);
            y += tl.step();
        }
        y += 34; // breathing room between turns
    }
    disp.full_refresh(surf.w, surf.h);
    y
}

/// Render a full reply as typeset Markdown, flowing across pages. A line that
/// would overrun the page moves whole to the next page (never cut off); when a
/// page fills it is saved to the notebook and the reply continues on a fresh
/// page. Returns the final content bottom (screen y).
fn render_reply(
    surf: &mut Surface,
    disp: &display::Display,
    nb: &mut notebook::Notebook,
    prose: &FontRef,
    mono: &FontRef,
    text: &str,
    start_y: i32,
) -> i32 {
    let blocks = markdown::parse(text);
    let max_w = SCREEN_W as i32 - 2 * MARGIN_X;
    let lines = typeset::layout(&blocks, prose, mono, reply_px(), MARGIN_X, max_w);
    let bottom = SCREEN_H as i32 - 40;
    let mut y = start_y;
    for tl in &lines {
        y += tl.top_gap;
        if y + tl.line.height as i32 > bottom {
            let page = surf.copy_rect(0, 0, surf.w, SCREEN_H);
            nb.push(transcript::Kind::Reply, SCREEN_H as i32, page);
            disp.full_refresh(surf.w, surf.h);
            surf.fill_rect(0, 0, surf.w, SCREEN_H, WHITE);
            y = 60;
        }
        typeset::blit(surf, &tl.line, tl.x, y, BLACK, false);
        y += typeset::advance(&tl.line);
    }
    disp.full_refresh(surf.w, surf.h);
    y
}

/// Summon a remembered page: snapshot today's page, clear the paper, and plan
/// the memory's rewriting — the date in a small hand, the writer's own strokes
/// exactly as they were penned, Tom's old reply beneath — all in faded ink.
fn conjure(
    font: &FontRef,
    store: &Option<memory::MemoryStore>,
    id: u64,
    surf: &mut Surface,
    disp: &display::Display,
) -> Option<State> {
    let s = store.as_ref()?;
    let entry = s.get(id)?.clone();
    let strokes = s.strokes(id).unwrap_or_default();
    eprintln!("muse: conjuring memory {id} ({})", memory::spoken_date(id));

    let saved = surf.copy_rect(0, 0, SCREEN_W, SCREEN_H);
    surf.fill_rect(0, 0, SCREEN_W, SCREEN_H, WHITE);
    disp.update_all(surf.w, surf.h);

    let mut all: Vec<Vec<(i32, i32, i32)>> = Vec::new();
    let mut region = BBox::empty();

    // The date, small and centered near the top, like a diary heading.
    let date = memory::spoken_date(entry.id);
    let mut raster = script::rasterize_line(font, &date, 54.0);
    script::thin(&mut raster);
    let x0 = (SCREEN_W as i32 - raster.width as i32) / 2;
    let mut ink_bottom = 64;
    for stroke in script::trace(&raster) {
        let mapped: Vec<(i32, i32, i32)> =
            stroke.iter().map(|&(sx, sy)| (x0 + sx, 64 + sy, 1)).collect();
        for &(x, y, r) in &mapped {
            region.add(x, y, r + 2);
            ink_bottom = ink_bottom.max(y);
        }
        all.push(mapped);
    }

    // The writer's own hand, exactly as it was penned.
    for stroke in &strokes {
        for &(x, y, r) in stroke {
            region.add(x, y, r + 2);
            ink_bottom = ink_bottom.max(y);
        }
        all.push(stroke.clone());
    }

    // Tom's old reply, below.
    if !entry.reply.is_empty() {
        let y = (ink_bottom + 130).min(SCREEN_H as i32 - 400);
        let reply = plan_reply(font, &entry.reply, Some(y));
        for stroke in reply.strokes {
            let mapped: Vec<(i32, i32, i32)> = stroke.iter().map(|&(x, y)| (x, y, 2)).collect();
            for &(x, y, r) in &mapped {
                region.add(x, y, r + 2);
            }
            all.push(mapped);
        }
    }

    Some(State::Conjuring {
        plan: ConjurePlan { strokes: all, stroke_i: 0, point_i: 0, region },
        next: Instant::now(),
        saved,
    })
}

/// Lay out reply text and produce screen-space strokes. `y_start` continues a
/// streamed reply below its previous chunk; None places the first chunk.
fn plan_reply(font: &FontRef, text: &str, y_start: Option<i32>) -> WritePlan {
    let px = reply_px();
    let max_w = (SCREEN_W as i32 - 2 * MARGIN_X) as f32;
    let lines = script::wrap(font, text, px, max_w);
    let line_h = (px * 1.25) as i32;
    let total_h = line_h * lines.len() as i32;
    let mut y = y_start.unwrap_or(((SCREEN_H as i32 - total_h) / 3).max(60));
    let mut strokes = Vec::new();
    let mut region = BBox::empty();
    let mut seed = 0x1234u32;
    let mut jitter = move || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 16) % 7) as i32 - 3
    };

    for line_text in &lines {
        let mut raster = script::rasterize_line(font, line_text, px);
        script::thin(&mut raster);
        let line_strokes = script::trace(&raster);
        let x0 = (SCREEN_W as i32 - raster.width as i32) / 2;
        let wobble = jitter();
        for s in line_strokes {
            let mapped: Vec<(i32, i32)> = s.iter().map(|&(sx, sy)| (x0 + sx, y + sy + wobble)).collect();
            for &(x, yy) in &mapped {
                region.add(x, yy, 5);
            }
            strokes.push(mapped);
        }
        y += line_h;
    }

    WritePlan { strokes, stroke_i: 0, point_i: 0, region, next_y: y }
}

/// Splice a streamed continuation chunk into a running write animation.
fn append_reply(font: &FontRef, plan: &mut WritePlan, more: &str) {
    let cont = plan_reply(font, more, Some(plan.next_y));
    if cont.strokes.is_empty() {
        return;
    }
    plan.region.add(cont.region.x0, cont.region.y0, 0);
    plan.region.add(cont.region.x1, cont.region.y1, 0);
    plan.strokes.extend(cont.strokes);
    plan.next_y = cont.next_y;
}
