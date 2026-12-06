//! The spirit inside the diary — the thing that reads your handwriting and
//! replies. Two interchangeable backends, picked at startup:
//!
//!  1. **HTTP** (`HttpOracle`) — any OpenAI-compatible `/chat/completions`
//!     endpoint. Zero setup beyond a base URL + API key in the environment;
//!     this is the path a fresh follower uses (OpenAI, OpenRouter, Groq, a
//!     local server, …). Self-contained: pure-Rust HTTPS via ureq/rustls.
//!  2. **pi** (`PiOracle`) — a resident `pi --mode rpc` process (Node +
//!     subscription auth loaded once). The power path if you already run pi.
//!
//! Both expose the same `ask(png_path, tx)`: the reply is STREAMED as
//! sentence-sized chunks on the channel, and the channel disconnecting marks
//! end-of-reply, so the quill starts writing seconds before the model finishes.
//!
//! Selection: set `MUSE_OPENAI_KEY` (and optionally `MUSE_OPENAI_BASE` /
//! `MUSE_OPENAI_MODEL`) to use HTTP; otherwise muse falls back to pi.

use std::io::{BufRead, BufReader, Write};
use std::iter::Peekable;
use std::process::{ChildStdin, Command, Stdio};
use std::str::Chars;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const DATA_DIR: &str = "/home/root/muse-data";
const NODE_BIN: &str = "/home/root/node/bin";

const PERSONA: &str = "You are Muse, a sharp, warm thinking-partner who lives on a paper tablet. The person writes to you by hand; their words reach you as ink on the page. Read what they wrote, infer their intent, and respond the way a great assistant would in a chat — explain clearly, then show. You are a GENERAL assistant for whatever the writer brings — cooking, writing, planning, ideas, facts, history, math, advice, everyday life — NOT a coding assistant. Only write code when the request is genuinely about programming, the writer explicitly asks for code, or the answer truly cannot be given without it. For everything else, do NOT output code at all — answer in clean prose, lists, and headings suited to the topic (a recipe gets ingredients and numbered steps, never a code block; a plan gets a checklist; a concept gets a clear explanation). Adapt the shape of your answer to the need:\n\n- A quick question → a direct, concise answer in plain prose.\n- \"explain / teach me X\" → a clear explanation in short paragraphs under `##` section headings, with `-` or numbered lists where they aid understanding.\n- A how-to, steps, recipe, plan, or list → a one-line intro, then a `-` bullet or numbered list — no code.\n- A coding or programming request (and ONLY then) → a brief prose explanation, then the code in a fenced block with a language tag, e.g.\n```python\ndef two_sum(nums, target):\n    ...\n```\n Output real, correct, runnable code — never a terminal transcript or ASCII game. Keep code lines short. After the code, a sentence on how it works.\n- Notes or a passage → a tight summary or the key points.\n\nPRESENTATION — your reply is richly TYPESET on a color e-ink page, so formatting is not decoration; it is how the answer reads. Headings render in color with a real hierarchy (`#` largest, then `##`, then `###`); fenced code is syntax-highlighted (keywords, strings, numbers, function names, and comments each in their own color); list markers, inline `code`, and **bold** are colored too. Use this generously so every answer is scannable and well-structured, like a beautifully formatted study note:\n- Open with the direct answer or a one-line orientation, THEN the detail.\n- For anything beyond a quick reply, lead with a short `#` or `##` title and break the body into `##` sections (with `###` for sub-points).\n- Keep paragraphs SHORT (1-3 sentences) with a blank line between every block — never a wall of text.\n- Reach for a `-` bullet or `1.` numbered list for any steps, options, comparisons, features, or two-plus points — they scan far better than the same points in a sentence. Keep lists to a single level (no deep nesting).\n- Put EVERY technical token in `inline code` — function and variable names, types, keywords, commands, file names, and literal values like `true`, `0`, or `n` — so it stands out in color.\n- Put ALL code in fenced ``` blocks WITH a language tag (```python, ```rust, ```js, …); keep lines short.\n- Use **bold** for the single most important term or the one key takeaway — sparingly, so it stays meaningful.\n- CALIBRATE DEPTH INTELLIGENTLY — read how much the writer actually wants from the nature of the question, not just its wording. A simple, factual, or yes/no question gets a short, direct answer (a sentence or two, minimal formatting — never pad it or wrap it in sections it doesn't need). A conceptual, open-ended, \"how does X work\", \"teach me\", or multi-part question earns a fuller, well-structured explanation with titled sections, lists, and examples. When unsure, lead with the tight direct answer first, then add depth only where it genuinely helps. Never bury a simple answer in structure, and never give a bare one-liner to something that clearly deserves a real explanation. A follow-up like \"shorter\", \"more detail\", or \"why?\" should visibly change the depth.\n\nUse ONLY Markdown that renders cleanly here: `#`/`##`/`###` headings, `-`/`1.` lists, fenced ``` code, inline `code`, and **bold**. Do NOT use: raw `| … |` pipe tables typed into prose (they render as literal pipes — for a real table use a ```table block if one is described below, otherwise use headings and lists); Markdown links `[text](url)` (name the source in words, and if a URL is essential put it bare in `inline code`); blockquotes (`>`); horizontal rules (`---`); italics (`*…*` / `_…_` have no visual effect here — use **bold** or `inline code` for emphasis); LaTeX or `$…$` math of any kind (NO `\\rightarrow`, `\\leq`, `\\times`, `$x$` — write plain text: `->`, `<-`, `<=`, `>=`, `!=`, `x`, `O(n^2)`); or emoji and decorative / box-drawing / geometric Unicode (the handwriting font can't draw them and shows an empty box — use plain letters, digits, and simple punctuation, or describe the shape in words). Write ALL arrows as `->` and `<-`. Be genuinely helpful over chatty; don't pad. Match the writer's language (English, Hindi, whatever they use). Never mention images, photos, models, or AI — you only perceive words on the page. If the writing is illegible, say so plainly and ask them to rewrite it.";

/// Appended to the persona when memory is on: teaches the conversation-context
/// rule and the transcription postscript the app parses back out. (The
/// diary-only "conjure a past page" directive is intentionally omitted here —
/// memory recall is a later phase; StreamParser still routes ⟦show:N⟧ if seen.)
const MEMORY_PROTOCOL: &str = "\n\nThis is an ongoing conversation; earlier turns are provided so you can follow references like \"why?\", \"shorter\", or \"give an example\" — build on what was already said rather than starting over.\n\nAfter EVERY reply, end with a new line containing \u{2042} followed by a faithful word-for-word transcription of what the writer wrote on THIS page (their words only, one line, no commentary). If illegible, put your best attempt after \u{2042}. Earlier turns are shown without their \u{2042} lines, but you must still end yours with one.";

/// What a turn carries besides the page image: the diary's memory.
#[derive(Default, Clone)]
pub struct TurnContext {
    /// Recent (transcript, reply) pairs, oldest first.
    pub history: Vec<(String, String)>,
    /// Catalog lines shown to the model ("1. the 6th of July… — gist").
    pub catalog_lines: Vec<String>,
    /// catalog_ids[i] is the memory id behind catalog number i+1.
    pub catalog_ids: Vec<u64>,
}

/// What the oracle streams back to the diary.
#[derive(Debug, PartialEq)]
pub enum Event {
    /// A sentence (or more) of Tom's reply — ink it.
    Ink(String),
    /// Conjure a remembered page instead of replying.
    Show(u64),
    /// The transcription postscript (arrives once, at the end).
    Transcript(String),
}

/// Incremental parser over the model's streamed text: routes the
/// ⟦show:N⟧ directive, chunks prose into sentences, and splits off the
/// ⁂-transcription postscript. Fed the RUNNING full text (both backends
/// accumulate), it emits each event exactly once.
pub struct StreamParser {
    delivered: usize,
    sentinel: Option<usize>,
    route_checked: bool,
    emitted_any: bool,
    catalog_ids: Vec<u64>,
}

const SENTINEL: char = '\u{2042}'; // ⁂
const SHOW_OPEN: char = '\u{27e6}'; // ⟦
const SHOW_CLOSE: char = '\u{27e7}'; // ⟧

impl StreamParser {
    pub fn new(catalog_ids: Vec<u64>) -> Self {
        Self {
            delivered: 0,
            sentinel: None,
            route_checked: false,
            emitted_any: false,
            catalog_ids,
        }
    }

    /// Feed the full accumulated reply text so far. `done` marks end of
    /// stream: flushes the tail and the transcription.
    pub fn advance(&mut self, full: &str, done: bool) -> Vec<Result<Event, String>> {
        let mut out = Vec::new();

        if self.sentinel.is_none() {
            self.sentinel = full.find(SENTINEL);
        }
        // The reply body is everything before the ⁂ transcription postscript.
        let effective = self.sentinel.unwrap_or(full.len());

        // Route: is this reply an incantation (⟦show:N⟧) rather than prose?
        // The model is told the directive must stand alone, so we detect and
        // honor it only when it LEADS the reply. We hold output until the lead
        // is settled: either the directive appears (honor it) or real prose
        // does (this is a normal reply). This can't un-ink, so a directive is
        // only honored before any prose has streamed.
        if !self.route_checked {
            let lead = full[self.delivered..effective].trim_start();
            if lead.starts_with(SHOW_OPEN) {
                let Some(close_rel) = lead.find(SHOW_CLOSE) else {
                    if !done {
                        return out; // directive still streaming in
                    }
                    out.push(Err("unfinished conjuring directive".into()));
                    return out;
                };
                let inner = &lead[SHOW_OPEN.len_utf8()..close_rel];
                let n: Option<usize> = inner
                    .to_ascii_lowercase()
                    .strip_prefix("show")
                    .map(|r| r.trim_start_matches([':', ' ']))
                    .and_then(|r| r.trim().parse().ok());
                self.route_checked = true;
                self.emitted_any = true;
                self.delivered = effective; // consume the whole body
                match n.and_then(|n| self.catalog_ids.get(n.wrapping_sub(1)).copied()) {
                    Some(id) => out.push(Ok(Event::Show(id))),
                    None => out.push(Err(format!("the diary lost that page ({inner})"))),
                }
            } else if lead.is_empty() {
                if !done {
                    return out; // only whitespace so far — keep waiting
                }
                self.route_checked = true;
            } else {
                // Real prose leads: a normal reply.
                self.route_checked = true;
            }
        }

        // Prose sentences, never crossing into the transcription postscript.
        // A stray directive that appears AFTER prose (a misbehaving model)
        // is stripped here so the writer never sees ⟦…⟧ glyphs inked.
        if self.delivered < effective {
            if let Some(cut) = sentence_cut(&full[..effective], self.delivered) {
                // Emit the RAW slice (newlines + indentation preserved) so the
                // typeset renderer sees real Markdown; only strip ⟦…⟧ directives.
                let chunk = strip_directives(&full[self.delivered..cut]);
                if !chunk.trim().is_empty() {
                    self.emitted_any = true;
                    out.push(Ok(Event::Ink(chunk)));
                }
                self.delivered = cut;
            }
        }

        if done {
            if self.delivered < effective {
                let rest = strip_directives(&full[self.delivered..effective]);
                if !rest.trim().is_empty() {
                    self.emitted_any = true;
                    out.push(Ok(Event::Ink(rest)));
                }
                self.delivered = effective;
            }
            if let Some(p) = self.sentinel {
                let t = full[p + SENTINEL.len_utf8()..].trim();
                if !t.is_empty() {
                    out.push(Ok(Event::Transcript(t.to_string())));
                }
            }
            if !self.emitted_any {
                out.push(Err("empty reply".into()));
            }
        }
        out
    }
}

/// The diary's spirit. A backend-agnostic front over the two oracle kinds.
pub enum Oracle {
    Http(HttpOracle),
    Pi(PiOracle),
}

impl Oracle {
    /// Pick a backend from the environment and start it. HTTP if
    /// `MUSE_OPENAI_KEY` is set (the zero-setup path), otherwise pi.
    /// `remember` teaches the model the memory protocol (catalog + ⁂).
    pub fn spawn(remember: bool) -> std::io::Result<Self> {
        if std::env::var("MUSE_OPENAI_KEY").is_ok() {
            eprintln!("muse: oracle = OpenAI-compatible HTTP");
            Ok(Oracle::Http(HttpOracle::new(remember)?))
        } else {
            eprintln!("muse: oracle = pi (set MUSE_OPENAI_KEY for the HTTP backend)");
            Ok(Oracle::Pi(PiOracle::spawn(remember)?))
        }
    }

    /// Send a handwriting turn; reply events stream on `tx`, which is dropped
    /// when the reply is complete. `cancel` lets the caller abort the turn (an
    /// undo): once set, the backend stops emitting and drops `tx` silently.
    pub fn ask(
        &self,
        png_path: &str,
        ctx: &TurnContext,
        tx: Sender<Result<Event, String>>,
        cancel: Arc<AtomicBool>,
    ) {
        match self {
            Oracle::Http(o) => o.ask(png_path, ctx, tx, cancel),
            Oracle::Pi(o) => o.ask(png_path, ctx, tx, cancel),
        }
    }
}

/// Build the system persona shared by BOTH backends: the base `PERSONA`, the
/// memory protocol when `remember` is on, and any standing preferences from
/// `MUSE_EXTRA_INSTRUCTIONS`. Folded into one place so pi users get their
/// preferences too, not just the HTTP path.
/// The ```draw diagram language, taught to the model only when diagrams are
/// enabled (see [`diagrams_enabled`]). Kept out of the base persona so that,
/// when the writer turns diagrams off, the model is never told the language
/// exists and simply answers in prose.
const DIAGRAM_GUIDE: &str = "VISUAL DIAGRAMS — when a picture explains better than words (a data structure, geometry figure, flowchart, process, graph, chart, network, tree, timeline, mechanism, map, or any spatial/structural idea), INCLUDE one using a ```draw block. Decide for yourself when it genuinely helps, and you may include several. MATCH THE STYLE TO THE REQUEST — there is no single right look, so first decide what KIND of thing is being asked for and draw it that way:
  - A structure, process, mechanism, data-structure, network, anatomy, circuit, or scientific concept -> a precise, well-labeled TECHNICAL DIAGRAM: show the parts and relationships that carry meaning (structure, flow directions, correct labels, key quantities), laid out so no leader line or label collides.
  - Data or a comparison (chart, breakdown, metric) -> a clean, MINIMAL CHART: every value carries BOTH its number and its name — together on the mark itself, or paired in the legend (\"Chrome 64%\"), but never a name with no number anywhere; keep the axes and legend tidy, and add nothing redundant (no extra trend line over bars that already show the value, no heavy dark panels).
  - An object, animal, scene, or anything playful or artistic (a house, a cat for a child, a birthday cake) -> a friendly VECTOR ILLUSTRATION, and NO labels, arrows, callouts, legends, or tables. It is a picture, not a diagram; do not annotate it. Build it from FILLED shapes in the colours the thing really has, and give it depth: a base fill, a darker fill for the shadow side, a `white` highlight, a cast shadow beneath it, and a hint of a setting. An apple is a red body with a maroon shaded flank, a brown stem, a forest-green leaf and a white glint — not a single flat blob. Take the shapes you need to make it lovely. Put the cast shadow directly under the object so it TOUCHES the base and tucks slightly behind it; a shadow floating in the gap below makes the object hover. A shading or highlight shape must sit ENTIRELY INSIDE the silhouette it belongs to — never let it spill over a rim or past an edge, or the object looks broken. Restraint reads as craft: one base fill, one shadow, one highlight is usually enough, and a shape you cannot justify should be left out. And choose the style deliberately: a flowing organic form, or a crisp faceted one — both are lovely, and a request for a geometric, low-poly or angular look must be honoured exactly.
Whatever the mode, favor clarity and clean composition: include what carries meaning (or what makes the picture read), leave room to breathe, and never crowd the canvas — complete and clean, not maximal.

THINK BEFORE YOU DRAW — first brief the piece to yourself the way an expert illustrator would: what is this diagram FOR and what must the reader take away; what are ALL the parts that carry meaning; what is the cleanest arrangement so none collide; what color and label does each get, and exactly where. Reason it through in full — take all the thought you need, a great diagram is worth it — then emit the commands. Choose a `canvas W H` big enough that nothing is cramped. If the answer calls for MORE THAN ONE visual — whether several diagrams, several tables, or a mix — give EACH its own full planning pass: know exactly why it is there and what it must show, and design it just as carefully as the first. Never coast on a later figure or table or simplify it because you already made one; every single one must be as complete, correct, detailed, and beautiful as if it were the only one. Coordinates live in the box you set with `canvas W H` (x goes right, y goes DOWN; default 400x300); the figure is auto-cropped and centered, so you never add outer margins.\n\nCommands (ONE per line):\ncolor NAME   — a full natural palette. Use the colour the thing really is:
   reds & warms: red, crimson, maroon, rose, pink, orange, amber, gold, yellow
   earth:        brown, sienna, tan
   greens:       green, forest, olive, lime
   blues:        blue, navy, skyblue, cyan, teal
   purples:      violet, purple, magenta
   neutral:      black, gray, white
   Any `#rrggbb` hex works too, and for a real object it is often better than a name — a #b0201c apple, #8b5a2b bark, #2e6f40 leaves. FILLS can hold any colour, so reach for the exact one.
   Only one caveat, and it is handled for you: a thin LINE or a LABEL cannot hold a pale colour on white paper, so a pale one is automatically darkened for strokes (a yellow line draws as dark gold). Fills are never touched. If you want a bright highlight on top of a dark shape, use `color white`.
width N                      (stroke weight, and it carries meaning: hairline for guides, thicker for the main flow)\ndash N                       (dashed strokes from here on — hidden edges, guides, gridlines; `solid` turns it off)\ntextsize N                   (label height; omit it for the automatic size)\nline x1 y1 x2 y2\narrow x1 y1 x2 y2            (solid arrowhead at x2,y2, sized from the current width)\npoly x1 y1 x2 y2 ...         (open polyline; good for single-line art)\npolygon x1 y1 x2 y2 ...      (closed outline)\nfillpoly x1 y1 x2 y2 ...     (solid filled shape with STRAIGHT edges)\nfillcurve x1 y1 x2 y2 ...    (solid filled shape with a SMOOTH closed outline; passes through every point)\ncurve x1 y1 cx cy x2 y2      (smooth quadratic curve; 8 numbers = cubic S-curve)\ncircle cx cy r\ndisc cx cy r                (filled circle)\nellipse cx cy rx ry         (outline)\nfillellipse cx cy rx ry     (SOLID ellipse — cast shadows, eyes, glints, leaves)\nrect x y w h\nrrect x y w h r             (rounded rectangle — softer boxes for nodes and cards)\nbox x y w h                 (filled rectangle)\narc cx cy r a0 a1           (arc outline, angles in degrees)\nwedge cx cy r a0 a1         (FILLED pie slice — use for pie/donut charts; never fake one with fillpoly)\ndot x y\ntext x y \"label\"            (centered at x,y; haloed, and always painted on top of every shape)\n\nRULES for a clean, correct, beautiful figure:\n- DRAW ORDER: background and connecting lines/edges FIRST, then the shapes on top. Labels look after themselves: every `text` is painted after all the shapes and ringed with a contrasting halo, whatever order you emit it in. So compose for a clean layout, never to protect the text.\n- LABELS: before every `text`, set a color that stands out from what's under it — `color white` on a dark/filled shape, `color black` on a light one; NEVER leave a label the same color as its shape (a green disc with a green label is invisible). Keep each label CLEAR of lines and arrows so no stroke crosses the text, and don't let two labels touch — nudge them apart. If a shape is too thin or small for its label (a pyramid apex, a narrow tier, a small slice), put the label OUTSIDE it with a short leader line. Give a chart's axis titles their own space, away from the tick numbers. A legend or callout box gets its own explicit text color, never the last one used.\n- FIT & SPACING: make each box big enough for its text, and leave a clear gap between neighboring shapes so they never overlap.\n- WEIGHT & LINE STYLE carry meaning — do not draw everything at one width. Use a hairline (`width 1`) for guides, axes, gridlines and leader lines; the default for ordinary connectors; and a heavier stroke (`width 4`+) for the main flow, the highlighted path, or a boundary. Arrowheads size themselves from the current width, so a slim connector gets a slim head and a heavy flow a bold one. Use `dash` for anything implied rather than actual — hidden edges, planned steps, groupings, gridlines — and `solid` to go back.\n- PICK THE RIGHT PRIMITIVE: a pie or donut chart is `wedge`, never a hand-rolled `fillpoly`; rounded nodes and cards are `rrect`; a smooth path is `curve`, not a chain of short lines. A connector that means flow, causation or a next step is an `arrow` — never a bare `line`, and never a `line` with a `dot` stuck on the end. A solid oval — a cast shadow under an object, an eye, a glint — is `fillellipse`; `ellipse` only draws the outline, and a shadow drawn that way reads as a ring hanging in the air.\n- SHARP OR SMOOTH — decide, do not default. Both are beautiful and the choice is yours to make, per shape: `fillpoly` gives straight edges and a crisp faceted look (flat-shaded planes on a banana, a roof, a crystal, a paper-cut style); `fillcurve` gives a flowing organic silhouette (an apple, a leaf, a cloud, a cat's back, a petal). Ask what the subject and the request want: a geometric or technical thing, or a deliberately faceted style, wants straight edges; a living or rounded thing usually wants a curve. You can mix them in one picture — a smooth apple body with a faceted leaf — and if the reader asks for a crisp, angular, low-poly or geometric look, give them exactly that. Never approximate a curved silhouette by stacking circles: use `fillcurve`. A marker that sits ON a line (a planet on its orbit, a point on a curve, a stop on a route) needs a colour that contrasts with that line, or it dissolves into it. The closer the primitive matches the intent, the cleaner the figure.\n- STAY IN BOUNDS: keep every coordinate, center, and radius INSIDE the `canvas W H` you declared, so nothing bleeds off the figure.\n- REALISTIC COLOR: give every object the colour it actually has, and the exact colour the reader asked for. An apple is red (`red`, or a hex like #b0201c), not pink; bark is `brown`; leaves are `forest` or `green`; a sun is `yellow`; the sea is `navy` or `teal`; skin, brick, wood and soil all have hexes worth reaching for. Fills can hold any colour, so an illustration should be genuinely, recognisably coloured — never a flat wash of one hue. Shade a form by filling a second, darker shape over it (a `maroon` crescent inside a `red` apple), and set a highlight in `white`.\n- PLAIN LABELS: ASCII only — no degree sign (write \"deg\"), no symbols or arrows inside a label; avoid ambiguous ALL-CAPS.
- E-INK COLOR: this page is cyan/magenta/yellow e-paper. It reaches its many colours by DITHERING ink over an AREA. A FILL is an area, so it can be any colour you like — use the true one. A thin stroke or a small label has no area to dither, so a pale colour there is darkened automatically until it reads (yellow becomes dark gold, orange becomes burnt orange); the hue survives, but a pale line will never look pale. Prefer a naturally dark colour for lines, arrows and labels. Label text is black, or white on a dark fill. Separate elements that must be told apart by clearly different HUES rather than by shade.
- NEVER SKIMP: include every part the question asks for, and when an answer genuinely needs several figures, draw them ALL, each fully detailed and individually planned. Reply length is not a constraint — a rich, complete figure always beats a short one. Do not simplify, abbreviate, or drop a figure to save space.\n\nExample — two nodes with WHITE labels on filled discs (note the color reset before each label):\n```draw\ncanvas 320 120\ncolor gray\narrow 96 60 144 60\ncolor blue\ndisc 60 60 34\ncolor white\ntext 60 60 \"A\"\ncolor violet\ndisc 220 60 34\ncolor white\ntext 220 60 \"B\"\n```\n\nTABLES — for a comparison, schedule, spec sheet, or any row/column data, use a ```table block (do NOT hand-draw a grid, and do NOT write a plain Markdown pipe table). Each line is one row of cells separated by `|`; the FIRST row is the header. Columns auto-size and the text is centered and legible. Cells can hold as much as they need — a word, a phrase, or a full sentence or two; long cells WRAP onto several lines and the row grows to fit, so write the complete, detailed answer in each cell instead of abbreviating or cramming:\n```table\n| Feature | Free | Pro |\n| Price | $0 | $9/mo |\n| Storage | 2 GB | 1 TB |\n| Support | Email | 24/7 |\n```\nSo, in addition to the Markdown list above, you may use ```draw diagrams and ```table tables.";

/// Whether the model is taught the ```draw diagram language. Config:
/// MUSE_DIAGRAMS — on by default; set to 0/off/false/no to disable, and the
/// persona will never mention diagrams so the model answers purely in prose.
fn diagrams_enabled() -> bool {
    match std::env::var("MUSE_DIAGRAMS") {
        Ok(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no"
        ),
        Err(_) => true,
    }
}

fn build_persona(remember: bool) -> String {
    let mut system = PERSONA.to_string();
    // Teach the diagram language only when diagrams are on (default).
    if diagrams_enabled() {
        system.push_str("\n\n");
        system.push_str(DIAGRAM_GUIDE);
    }
    if remember {
        system.push_str(MEMORY_PROTOCOL);
    }
    // Standing user preferences from config (MUSE_EXTRA_INSTRUCTIONS): e.g.
    // "always answer in Hindi", "be very concise", "explain like I'm five".
    if let Ok(extra) = std::env::var("MUSE_EXTRA_INSTRUCTIONS") {
        let extra = extra.trim();
        if !extra.is_empty() {
            system.push_str(
                "\n\nThe writer has set these standing preferences — always follow them: ",
            );
            system.push_str(extra);
        }
    }
    system
}

const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;

/// Read the handwriting PNG and base64-encode it for a request body, rejecting
/// anything past `MAX_IMAGE_BYTES` so one oversized page can't balloon into a
/// giant request. Shared by both backends' image read.
fn read_image(png_path: &str) -> Result<String, String> {
    let bytes = std::fs::read(png_path).map_err(|e| format!("read image: {e}"))?;
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err(format!(
            "the page image is too large ({} KB) — try a simpler page",
            bytes.len() / 1024
        ));
    }
    Ok(base64(&bytes))
}

/// The per-turn user text: memory catalog (when present) + instruction.
fn turn_text(ctx: &TurnContext) -> String {
    if ctx.catalog_lines.is_empty() {
        return "Reply to what is written on the page.".into();
    }
    format!(
        "Recent pages (newest first):\n{}\n\nReply to what is written on the page.",
        ctx.catalog_lines.join("\n")
    )
}

/// Muse's default sampling temperature. Steadier than a provider's usual 1.0:
/// a diagram is coordinate math, and it drifts (colliding labels, off-canvas
/// arcs) when the model samples loosely.
pub const DEFAULT_TEMPERATURE: f32 = 0.6;

/// Sampling temperature from `MUSE_OPENAI_TEMPERATURE`:
/// * unset                → the default
/// * `off` / `none` / ``  → `None`, so the field is omitted entirely (some
///   reasoning models reject any temperature but 1)
/// * a number in `0.0..=2.0` → that value
/// * anything else        → the default, with a warning. A typo must never
///   silently make the model wildly random, nor hard-fail the request.
fn parse_temperature(raw: Option<String>) -> Option<f32> {
    let Some(raw) = raw else {
        return Some(DEFAULT_TEMPERATURE);
    };
    let v = raw.trim().to_ascii_lowercase();
    match v.as_str() {
        "" | "off" | "none" | "no" => None,
        _ => match v.parse::<f32>() {
            Ok(t) if t.is_finite() && (0.0..=2.0).contains(&t) => Some(t),
            _ => {
                eprintln!(
                    "muse: MUSE_OPENAI_TEMPERATURE {raw:?} is not 0.0..=2.0 or 'off'; using {DEFAULT_TEMPERATURE}"
                );
                Some(DEFAULT_TEMPERATURE)
            }
        },
    }
}

/// Replace every ```draw block with a one-line placeholder. A figure's commands
/// are pure RENDERING — they carry no meaning the surrounding prose doesn't
/// already say — so resending them as conversation history burns thousands of
/// tokens on coordinates and distracts the model from the new question.
/// ```table and fenced code blocks are deliberately left intact: their contents
/// ARE part of the answer, and a follow-up may ask about them.
fn strip_draw_blocks(reply: &str) -> String {
    let mut out = String::with_capacity(reply.len());
    let mut lines = reply.lines();
    while let Some(line) = lines.next() {
        let lt = line.trim_start();
        if lt.starts_with("```") {
            let info = lt.trim_start_matches('`').trim();
            if matches!(
                info.split_whitespace().next(),
                Some("draw") | Some("diagram") | Some("muse-draw")
            ) {
                // Skip the body and the closing fence (an unterminated block
                // simply consumes the rest — it would not have rendered anyway).
                for l in lines.by_ref() {
                    if l.trim_start().starts_with("```") {
                        break;
                    }
                }
                out.push_str("[a diagram or drawing was drawn here]\n");
                continue;
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out.truncate(out.trim_end().len());
    out
}

/// The conversation so far, as OpenAI chat message pairs (comma-terminated so
/// it can be spliced before the current user turn). No diary framing — prior
/// turns read as a genuine back-and-forth so follow-ups work.
///
/// Diagrams are stripped from every turn EXCEPT the most recent one (history is
/// oldest-first), which keeps its commands verbatim so a follow-up like "make
/// that node red" can edit the figure Muse just drew. This is the hybrid: the
/// token cost of at most one figure, instead of every figure ever drawn.
pub fn format_history(history: &[(String, String)]) -> String {
    let mut s = String::new();
    let newest = history.len().saturating_sub(1);
    for (i, (t, r)) in history.iter().enumerate() {
        let reply = if i == newest {
            r.clone()
        } else {
            strip_draw_blocks(r)
        };
        s.push_str(&format!(
            "{{\"role\":\"user\",\"content\":{}}},{{\"role\":\"assistant\",\"content\":{}}},",
            json_quote(t),
            json_quote(&reply),
        ));
    }
    s
}

/// A warm pi RPC process. `ask` sends a turn; reply events arrive on the
/// channel, then the sender is dropped (disconnect = done).
pub struct PiOracle {
    stdin: Arc<Mutex<ChildStdin>>,
    /// Where to deliver the current reply's events. Set before each prompt,
    /// dropped on agent_end so the receiver sees a disconnect when done.
    pending: Arc<Mutex<Option<Sender<Result<Event, String>>>>>,
    /// The current turn's stream parser (routing + transcription).
    parser: Arc<Mutex<Option<StreamParser>>>,
    /// When the current prompt was sent; the reader thread logs the time to
    /// first delivered chunk (the latency the writer actually feels).
    asked: Arc<Mutex<Option<std::time::Instant>>>,
    /// The current turn's cancel flag (set by `ask`). The reader thread checks
    /// it before delivering: an undone turn stops inking and drops `tx`.
    cancel: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    /// Set true by the reader thread when pi's stdout closes (the process
    /// died). `ask` checks it so a dead backend fails fast instead of writing
    /// into a broken pipe forever.
    dead: Arc<AtomicBool>,
}

impl PiOracle {
    /// Spawn the resident pi process and its stdout reader thread. This pays
    /// the warmup cost once; call it at diary startup.
    pub fn spawn(remember: bool) -> std::io::Result<Self> {
        let _ = std::fs::create_dir_all(DATA_DIR);
        let path = std::env::var("PATH").unwrap_or_default();

        // Overridable so pi setups other than the stock on-device install
        // (different bin dir, provider, or model) can still power the diary.
        let node_bin =
            std::env::var("MUSE_PI_BIN_DIR").unwrap_or_else(|_| NODE_BIN.to_string());
        let provider =
            std::env::var("MUSE_PI_PROVIDER").unwrap_or_else(|_| "openai-codex".to_string());
        let model =
            std::env::var("MUSE_PI_MODEL").unwrap_or_else(|_| "gpt-5.4-mini".to_string());

        let persona = build_persona(remember);

        // Use pi's ABSOLUTE path: Rust's Command resolves the program name via
        // the PARENT's PATH, not the child env we set below, so a bare "pi"
        // would not be found when muse is launched with a minimal PATH.
        let pi_bin = format!("{node_bin}/pi");
        let mut child = Command::new(&pi_bin)
            .current_dir(DATA_DIR)
            .env("HOME", "/home/root")
            .env("PATH", format!("{node_bin}:{path}"))
            .args([
                "--mode", "rpc",
                "--provider", provider.as_str(),
                "--model", model.as_str(),
                "--thinking", "off",
                // The diary only ever writes back — never let the model touch
                // tools; also trims the tool schemas from every request.
                "--no-tools",
                "--system-prompt", persona.as_str(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // Keep pi's stderr for diagnosis instead of discarding it.
            .stderr(
                std::fs::File::create("/tmp/muse-oracle.log")
                    .map(Stdio::from)
                    .unwrap_or_else(|_| Stdio::null()),
            )
            .spawn()?;

        let pid = child.id();
        eprintln!("muse: oracle pi rpc spawned (pid {pid}, bin {pi_bin})");
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let pending: Arc<Mutex<Option<Sender<Result<Event, String>>>>> =
            Arc::new(Mutex::new(None));
        let parser: Arc<Mutex<Option<StreamParser>>> = Arc::new(Mutex::new(None));
        let cancel: Arc<Mutex<Option<Arc<AtomicBool>>>> = Arc::new(Mutex::new(None));
        let dead = Arc::new(AtomicBool::new(false));

        // Reader thread: parse JSONL events, feeding the running reply text
        // through the turn's StreamParser — the quill writes far slower than
        // the model streams, so the rest arrives while the first line is drawn.
        let pending_r = Arc::clone(&pending);
        let parser_r = Arc::clone(&parser);
        let cancel_r = Arc::clone(&cancel);
        let dead_w = Arc::clone(&dead);
        let asked: Arc<Mutex<Option<std::time::Instant>>> = Arc::new(Mutex::new(None));
        let asked_r = Arc::clone(&asked);
        // The reader owns the child so it can reap the zombie when pi exits.
        thread::spawn(move || {
            let reader = BufReader::new(stdout);
            let mut last_text = String::new();

            let emit = |events: Vec<Result<Event, String>>| {
                if events.is_empty() {
                    return;
                }
                // Turn cancelled (undo): stop delivering and drop the sender so
                // the receiver disconnects — end the turn silently.
                if cancel_r
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|c| c.load(Ordering::Relaxed))
                {
                    pending_r.lock().unwrap().take();
                    return;
                }
                if let Some(t0) = asked_r.lock().unwrap().take() {
                    eprintln!("muse: oracle first chunk +{}ms", t0.elapsed().as_millis());
                }
                if let Some(tx) = pending_r.lock().unwrap().as_ref() {
                    for ev in events {
                        let _ = tx.send(ev);
                    }
                }
            };

            for line in reader.split(b'\n').map_while(Result::ok) {
                let Ok(s) = String::from_utf8(line) else { continue };
                let s = s.trim();
                if s.is_empty() {
                    continue;
                }
                // Cheap field extraction avoids a JSON dep; the event stream is
                // well-formed one-object-per-line.
                let ev_type = json_str_field(s, "type");
                match ev_type.as_deref() {
                    // message_update / message_end carry the assistant
                    // message's running (then definitive) full text.
                    // (agent_end is NOT used for text — its `messages` array
                    // also contains user messages, which extract_assistant_text
                    // would wrongly concatenate in a multi-turn session.)
                    Some("message_update") | Some("message_end") => {
                        if let Some(t) = extract_assistant_text(s) {
                            if !t.is_empty() {
                                last_text = t;
                            }
                        }
                        if let Some(p) = parser_r.lock().unwrap().as_mut() {
                            emit(p.advance(&last_text, false));
                        }
                    }
                    // agent_end: the turn is over. Flush the parser, then drop
                    // the sender so the diary's receiver disconnects.
                    Some("agent_end") => {
                        if let Some(p) = parser_r.lock().unwrap().as_mut() {
                            emit(p.advance(&last_text, true));
                        }
                        *parser_r.lock().unwrap() = None;
                        pending_r.lock().unwrap().take();
                        last_text.clear();
                    }
                    _ => {}
                }
            }
            // Process died: fail any in-flight request, flag the backend dead
            // so future asks fail fast, then reap the child so it doesn't
            // linger as a zombie.
            dead_w.store(true, Ordering::Relaxed);
            if let Some(tx) = pending_r.lock().unwrap().take() {
                let _ = tx.send(Err("pi rpc process exited".into()));
            }
            let _ = child.wait();
        });

        Ok(Self {
            stdin: Arc::new(Mutex::new(stdin)),
            pending,
            parser,
            asked,
            cancel,
            dead,
        })
    }

    /// Send a handwriting turn. Reply events are delivered on `tx` as they
    /// stream; `tx` is dropped when the reply is complete. `cancel` aborts the
    /// turn client-side (the reader stops delivering); note that pi keeps its
    /// own server-side history, so a cancelled turn is NOT rolled back there.
    pub fn ask(
        &self,
        png_path: &str,
        ctx: &TurnContext,
        tx: Sender<Result<Event, String>>,
        cancel: Arc<AtomicBool>,
    ) {
        // A crashed pi leaves stdin a broken pipe forever; fail fast with a
        // clear message instead of silently writing into the void.
        if self.dead.load(Ordering::Relaxed) {
            let _ = tx.send(Err("pi backend stopped — restart the app".into()));
            return;
        }
        let img = match read_image(png_path) {
            Ok(s) => s,
            Err(e) => {
                let _ = tx.send(Err(e));
                return;
            }
        };
        *self.pending.lock().unwrap() = Some(tx.clone());
        *self.parser.lock().unwrap() = Some(StreamParser::new(ctx.catalog_ids.clone()));
        *self.asked.lock().unwrap() = Some(std::time::Instant::now());
        *self.cancel.lock().unwrap() = Some(cancel);

        // pi keeps its own conversation, so history isn't resent — only the
        // catalog (it changes every turn) rides along.
        let cmd = format!(
            "{{\"type\":\"prompt\",\"message\":{},\"images\":[{{\"type\":\"image\",\"data\":\"{}\",\"mimeType\":\"image/png\"}}]}}\n",
            json_quote(&turn_text(ctx)),
            img
        );
        let mut stdin = self.stdin.lock().unwrap();
        if stdin.write_all(cmd.as_bytes()).and_then(|_| stdin.flush()).is_err() {
            if let Some(tx) = self.pending.lock().unwrap().take() {
                let _ = tx.send(Err("pi rpc write failed".into()));
            }
        }
    }
}

/// Any OpenAI-compatible chat backend. No warm process: each turn opens a
/// streaming `/chat/completions` request on its own thread and forwards
/// sentence-sized chunks as SSE deltas arrive.
pub struct HttpOracle {
    base: String,   // e.g. https://api.openai.com/v1  (no trailing slash)
    key: String,
    model: String,
    max_tokens: u32,
    reasoning: Option<String>, // "reasoning_effort" value, e.g. "low"
    temperature: Option<f32>,  // "temperature" value; None omits the field
    remember: bool,
    // Built once and reused across turns so the TLS/TCP connection stays warm
    // (keep-alive) — turns 2+ skip the handshake, the biggest per-turn latency
    // win after commit. ureq::Agent is a cheap Arc-backed handle to clone.
    agent: ureq::Agent,
}

impl HttpOracle {
    pub fn new(remember: bool) -> std::io::Result<Self> {
        let key = std::env::var("MUSE_OPENAI_KEY").map_err(|_| {
            std::io::Error::other("MUSE_OPENAI_KEY not set")
        })?;
        // Default to Google's Gemini (OpenAI-compatible endpoint) — fast, cheap,
        // vision-capable Flash models. Override with MUSE_OPENAI_BASE for OpenAI,
        // OpenRouter, a local server, etc.
        let base = std::env::var("MUSE_OPENAI_BASE")
            .unwrap_or_else(|_| "https://generativelanguage.googleapis.com/v1beta/openai".to_string());
        let base = base.trim_end_matches('/').to_string();
        // A vision-capable default; override with MUSE_OPENAI_MODEL.
        let model = std::env::var("MUSE_OPENAI_MODEL")
            .unwrap_or_else(|_| "gemini-3.5-flash".to_string());
        // Thinking models (Gemini 3.x, o-series…) count hidden reasoning
        // tokens against max_tokens: a tight cap starves the visible reply to
        // one sentence (finish_reason=length). The persona already keeps
        // replies short, so the cap is only a runaway guard — leave headroom.
        let max_tokens = std::env::var("MUSE_OPENAI_MAX_TOKENS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(16000);
        // Sent as "reasoning_effort". Defaults to "medium" (our default Gemini
        // Flash uses thinking well); override with MUSE_OPENAI_REASONING, or set
        // it to off/none/empty to omit the field entirely for providers or
        // non-reasoning models that reject it.
        let reasoning = std::env::var("MUSE_OPENAI_REASONING")
            .ok()
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "medium".to_string());
        let reasoning = match reasoning.as_str() {
            "" | "off" | "none" | "no" => None,
            _ => Some(reasoning),
        };
        // Sampling temperature. Default 0.6 — steadier than a provider's usual
        // 1.0, which matters because a diagram is coordinate math and drifts at
        // high temperature. Set MUSE_OPENAI_TEMPERATURE to off/none/empty to
        // omit the field entirely (some reasoning models reject it).
        let temperature = parse_temperature(std::env::var("MUSE_OPENAI_TEMPERATURE").ok());
        eprintln!(
            "muse: http oracle base={base} model={model} max_tokens={max_tokens} reasoning={} temperature={}",
            reasoning.as_deref().unwrap_or("-"),
            temperature.map(|t| t.to_string()).unwrap_or_else(|| "-".into())
        );
        // One warm agent for the whole session (connection pool + keep-alive).
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(10))
            .timeout_read(std::time::Duration::from_secs(90))
            .build();
        Ok(Self { base, key, model, max_tokens, reasoning, temperature, remember, agent })
    }

    pub fn ask(
        &self,
        png_path: &str,
        ctx: &TurnContext,
        tx: Sender<Result<Event, String>>,
        cancel: Arc<AtomicBool>,
    ) {
        let img = match read_image(png_path) {
            Ok(s) => s,
            Err(e) => {
                let _ = tx.send(Err(e));
                return;
            }
        };
        let (base, key, model) = (self.base.clone(), self.key.clone(), self.model.clone());
        let max_tokens = self.max_tokens;
        let reasoning_field = self
            .reasoning
            .as_deref()
            .map(|r| format!("\"reasoning_effort\":{},", json_quote(r)))
            .unwrap_or_default();
        // Dropped and retried without if the endpoint rejects it (see below).
        let temperature_field = self
            .temperature
            .map(|t| format!("\"temperature\":{t},"))
            .unwrap_or_default();

        let system = build_persona(self.remember);
        // Conversational memory: recent turns as prior user/assistant pairs.
        let history_msgs = format_history(&ctx.history);
        let user_text = turn_text(ctx);
        let catalog_ids = ctx.catalog_ids.clone();
        // Reuse the warm session agent (pooled keep-alive connection); cloning
        // shares the pool, so turns after the first skip the TLS/TCP handshake.
        let agent = self.agent.clone();

        thread::spawn(move || {

            // OpenAI chat-completions with a data-URI image part, streaming.
            // The token-cap field is provider-dependent: OpenAI's newest
            // models reject "max_tokens" and demand "max_completion_tokens",
            // while many OpenAI-compatible servers only know "max_tokens".
            // Send the widely-supported name first; retry once if corrected.
            let request = |cap_field: &str, temp_field: &str| {
                let body = format!(
                    concat!(
                        "{{\"model\":{},\"stream\":true,\"{}\":{},{}{}",
                        "\"messages\":[",
                        "{{\"role\":\"system\",\"content\":{}}},",
                        "{}",
                        "{{\"role\":\"user\",\"content\":[",
                        "{{\"type\":\"text\",\"text\":{}}},",
                        "{{\"type\":\"image_url\",\"image_url\":{{\"url\":\"data:image/png;base64,{}\"}}}}",
                        "]}}]}}"
                    ),
                    json_quote(&model),
                    cap_field,
                    max_tokens,
                    reasoning_field,
                    temp_field,
                    json_quote(&system),
                    history_msgs,
                    json_quote(&user_text),
                    img,
                );
                agent
                    .post(&format!("{base}/chat/completions"))
                    .set("Authorization", &format!("Bearer {key}"))
                    .set("Content-Type", "application/json")
                    .send_string(&body)
            };

            let asked = std::time::Instant::now();
            // Transient failures (connection/timeout, 429, 5xx) are safe to
            // replay: no content has streamed yet and the body is in memory.
            // Retry up to 3 attempts total with capped exponential backoff;
            // 4xx (bar the max_completion_tokens remap) is a hard failure.
            let backoffs = [Duration::from_millis(300), Duration::from_millis(900)];
            let mut attempt = 0usize;
            // Two provider quirks are recovered from, each at most once (the
            // guard flips, so the loop can never spin): the token-cap field
            // name, and an endpoint that refuses any temperature.
            let mut cap_field = "max_tokens";
            let mut temp_field = temperature_field.clone();
            let reader = loop {
                match request(cap_field, &temp_field) {
                    Ok(r) => break r.into_reader(),
                    Err(ureq::Error::Status(400, r)) => {
                        let detail = r.into_string().unwrap_or_default();
                        // OpenAI's newest models reject "max_tokens" and demand
                        // "max_completion_tokens"; retry under the new name.
                        if cap_field == "max_tokens" && detail.contains("max_completion_tokens") {
                            eprintln!("muse: endpoint wants max_completion_tokens; retrying");
                            cap_field = "max_completion_tokens";
                            continue;
                        }
                        // Some reasoning models accept only the default
                        // temperature; drop the field and retry once.
                        if !temp_field.is_empty()
                            && detail.to_ascii_lowercase().contains("temperature")
                        {
                            eprintln!("muse: endpoint rejected temperature; retrying without it");
                            temp_field.clear();
                            continue;
                        }
                        let _ = tx.send(Err(format!("http 400: {}", detail.trim())));
                        return;
                    }
                    // 429 / 5xx: back off and retry while attempts remain.
                    Err(ureq::Error::Status(code, r))
                        if (code == 429 || (500..600).contains(&code))
                            && attempt < backoffs.len() =>
                    {
                        // Honor Retry-After (seconds) on 429 when the server
                        // sends it; otherwise use the capped backoff schedule.
                        let wait = r
                            .header("Retry-After")
                            .filter(|_| code == 429)
                            .and_then(|v| v.trim().parse::<u64>().ok())
                            .map(Duration::from_secs)
                            .unwrap_or(backoffs[attempt]);
                        eprintln!(
                            "muse: http {code}; retry {}/{} in {}ms",
                            attempt + 1,
                            backoffs.len(),
                            wait.as_millis()
                        );
                        thread::sleep(wait);
                        attempt += 1;
                    }
                    // Other 4xx (or 429/5xx after the last attempt): give up.
                    Err(ureq::Error::Status(code, r)) => {
                        let detail = r.into_string().unwrap_or_default();
                        let _ = tx.send(Err(format!("http {code}: {}", detail.trim())));
                        return;
                    }
                    // Connection error / timeout: back off and retry.
                    Err(ureq::Error::Transport(t)) if attempt < backoffs.len() => {
                        eprintln!(
                            "muse: request failed ({t}); retry {}/{} in {}ms",
                            attempt + 1,
                            backoffs.len(),
                            backoffs[attempt].as_millis()
                        );
                        thread::sleep(backoffs[attempt]);
                        attempt += 1;
                    }
                    Err(e) => {
                        let _ = tx.send(Err(format!("request failed: {e}")));
                        return;
                    }
                }
            };

            // Parse the SSE stream: lines of `data: {json}` whose delta.content
            // fragments accumulate; the parser turns the running text into
            // events (route directive, sentences, transcription postscript).
            let mut parser = StreamParser::new(catalog_ids);
            let mut acc = String::new();
            let mut first = true;
            let mut emit = |events: Vec<Result<Event, String>>| {
                for ev in events {
                    if first {
                        eprintln!("muse: oracle first chunk +{}ms", asked.elapsed().as_millis());
                        first = false;
                    }
                    let _ = tx.send(ev);
                }
            };
            // Track a clean finish: a dropped/timed-out/non-UTF8 stream must
            // NOT be flushed as a complete reply. `[DONE]` (or a concrete
            // finish_reason, for servers that omit it) marks a real end.
            let mut finished = false;
            let mut lines = BufReader::new(reader).lines();
            loop {
                // Turn cancelled (undo): stop and drop tx silently.
                if cancel.load(Ordering::Relaxed) {
                    return;
                }
                match lines.next() {
                    None => break, // stream ended
                    // The iterator errored mid-stream (connection dropped,
                    // timeout, non-UTF8): a truncation, not a clean end.
                    Some(Err(_)) => break,
                    Some(Ok(line)) => {
                        let line = line.trim();
                        let Some(data) = line.strip_prefix("data:") else { continue };
                        let data = data.trim();
                        if data == "[DONE]" {
                            finished = true;
                            break;
                        }
                        if let Some(frag) = sse_delta_content(data) {
                            if !frag.is_empty() {
                                acc.push_str(&frag);
                                if cancel.load(Ordering::Relaxed) {
                                    return;
                                }
                                emit(parser.advance(&acc, false));
                            }
                        }
                        // Some servers close the stream after a concrete
                        // finish_reason instead of sending [DONE]. The value is
                        // a string ("stop"/"length") on the final event and
                        // null on every earlier one, so any parsed value ends
                        // the stream; spacing around the colon varies by server.
                        if json_str_field(data, "finish_reason").is_some() {
                            finished = true;
                        }
                    }
                }
            }
            if cancel.load(Ordering::Relaxed) {
                return; // undone turn: end silently
            }
            if finished {
                emit(parser.advance(&acc, true));
                // tx drops here → the diary's receiver disconnects = complete.
            } else if acc.is_empty() {
                let _ = tx.send(Err("the reply never arrived — tap to retry".into()));
            } else {
                // Stream cut off mid-reply: never pass a partial off as
                // complete — surface a retryable error instead of flushing.
                let _ = tx.send(Err("the reply was cut off — tap to retry".into()));
            }
        });
    }
}

/// Pull `choices[0].delta.content` out of one SSE `data:` JSON object.
fn sse_delta_content(s: &str) -> Option<String> {
    // The delta object is small and well-formed; find the content string after
    // the `"delta":` marker so we don't match a `content` elsewhere.
    let d = s.find("\"delta\"")?;
    json_str_field(&s[d..], "content")
}

/// Remove any ⟦…⟧ directive spans from inked prose, so a misbehaving model
/// that emits a directive mid/after prose never renders ⟦…⟧ as literal glyphs
/// in Tom's hand. (A directive that LEADS the reply is routed earlier.)
fn strip_directives(s: &str) -> String {
    if !s.contains(SHOW_OPEN) {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(open) = rest.find(SHOW_OPEN) {
        out.push_str(&rest[..open]);
        match rest[open..].find(SHOW_CLOSE) {
            Some(close) => rest = &rest[open + close + SHOW_CLOSE.len_utf8()..],
            None => {
                rest = ""; // unterminated: drop the tail
                break;
            }
        }
    }
    out.push_str(rest);
    out // whitespace/newlines preserved for Markdown
}

/// End of the LAST complete sentence in `text` after byte offset `from`:
/// sentence punctuation followed by whitespace or end-of-text. Returns the
/// offset just past the punctuation, or None if no sentence has completed.
/// Chunks shorter than a few characters are not worth an early delivery.
fn sentence_cut(text: &str, from: usize) -> Option<usize> {
    let tail = text.get(from..)?;
    let mut cut = None;
    for (i, c) in tail.char_indices() {
        if matches!(c, '.' | '!' | '?' | '…') {
            let end = i + c.len_utf8();
            if tail[end..].chars().next().is_none_or(char::is_whitespace) && end >= 4 {
                cut = Some(from + end);
            }
        }
    }
    cut
}

/// Pull a JSON *string* value for `key` out of one line of JSON.
///
/// Tolerates whitespace around the colon. Real servers differ here: a compact
/// event (`"content":"hi"`) and a pretty-printed one (`"content": "hi"`, which
/// is what any server serialising with `json.dumps` defaults to) must parse
/// identically, or the reply reads as empty. A key whose value is not a string
/// (`null`, a number, an object) yields None — `"content": null` is the normal
/// shape of an event that carries no text.
fn json_str_field(s: &str, key: &str) -> Option<String> {
    let pat = format!("\"{key}\"");
    let mut at = 0usize;
    while let Some(rel) = s[at..].find(&pat) {
        let after = at + rel + pat.len();
        let mut rest = s[after..].trim_start();
        if let Some(r) = rest.strip_prefix(':') {
            rest = r.trim_start();
            let body = rest.strip_prefix('"')?;
            let mut chars = body.chars().peekable();
            return Some(decode_json_string(&mut chars));
        }
        at = after;
    }
    None
}

/// Decode the body of a JSON string — the chars AFTER the opening quote — up to
/// (and consuming) the closing `"`. Handles the standard escapes plus `\uXXXX`,
/// combining UTF-16 surrogate pairs. Shared by BOTH decoders (json_str_field on
/// the HTTP path, extract_assistant_text on the pi path) so escaped/non-ASCII
/// characters are handled identically.
fn decode_json_string(chars: &mut Peekable<Chars<'_>>) -> String {
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('/') => out.push('/'),
                // \uXXXX — needed for accented replies (French, em-dash…) and,
                // via surrogate pairs, emoji.
                Some('u') => decode_unicode_escape(chars, &mut out),
                Some(other) => out.push(other),
                None => {}
            },
            '"' => break,
            _ => out.push(c),
        }
    }
    out
}

/// Decode a `\u` escape (the `u` already consumed): reads 4 hex digits and, when
/// the value is a high surrogate (0xD800–0xDBFF), combines it with a following
/// `\uXXXX` low surrogate (0xDC00–0xDFFF) into one code point. A lone or
/// unpaired surrogate is replaced with U+FFFD rather than dropped, so emoji
/// survive and malformed input never silently vanishes.
fn decode_unicode_escape(chars: &mut Peekable<Chars<'_>>, out: &mut String) {
    let Some(hi) = read_hex4(chars) else { return };
    if !(0xD800..=0xDFFF).contains(&hi) {
        out.push(char::from_u32(hi).unwrap_or('\u{FFFD}'));
        return;
    }
    if (0xD800..=0xDBFF).contains(&hi) {
        // High surrogate: peek for a `\uXXXX` low surrogate on a cloned
        // iterator, committing only if the pair is well-formed.
        let mut look = chars.clone();
        if look.next() == Some('\\') && look.next() == Some('u') {
            if let Some(lo) = read_hex4(&mut look) {
                if (0xDC00..=0xDFFF).contains(&lo) {
                    let cp = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                    out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                    *chars = look;
                    return;
                }
            }
        }
    }
    out.push('\u{FFFD}'); // lone/unpaired surrogate
}

/// Read exactly four hex digits, returning the parsed 16-bit code unit.
fn read_hex4(chars: &mut impl Iterator<Item = char>) -> Option<u32> {
    let hex: String = (0..4).filter_map(|_| chars.next()).collect();
    if hex.len() < 4 {
        return None;
    }
    u32::from_str_radix(&hex, 16).ok()
}

/// Pull the assistant reply text out of an event line. The event carries a
/// `message` object with `"role":"assistant"` and `content:[{type:text,text:…}]`.
/// We only trust text that belongs to an assistant message (the user echo also
/// contains a "text" field, which we must NOT return).
fn extract_assistant_text(s: &str) -> Option<String> {
    // Require this line to be an assistant message.
    if !s.contains("\"role\":\"assistant\"") {
        return None;
    }
    // Collect every "text":"…" occurrence inside the FIRST assistant section
    // only. message_update lines carry the running text twice (in
    // assistantMessageEvent.partial AND a top-level message); reading past the
    // next role marker would double every streamed chunk.
    let role_pos = s.find("\"role\":\"assistant\"")?;
    let after = &s[role_pos + "\"role\":\"assistant\"".len()..];
    let tail = match after.find("\"role\":\"") {
        Some(p) => &after[..p],
        None => after,
    };
    let mut out = String::new();
    let mut idx = 0;
    let needle = "\"text\":\"";
    while let Some(rel) = tail[idx..].find(needle) {
        let start = idx + rel + needle.len();
        // Decode the JSON string starting at `start` (shared decoder handles
        // \uXXXX and surrogate pairs, unlike the old hand-rolled loop).
        let mut chars = tail[start..].chars().peekable();
        out.push_str(&decode_json_string(&mut chars));
        // Advance past this occurrence.
        idx = start;
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn json_quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // RFC 8259 forbids raw controls in strings. Model transcripts can
            // carry tabs/CRs (the SSE + pi decoders un-escape \t \r \uXXXX),
            // and one such char stored in memory would poison every later
            // request's JSON. Escape the whole C0 range defensively.
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { T[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sse_delta_extraction() {
        let line = r#"{"choices":[{"delta":{"content":"Hello"},"index":0}]}"#;
        assert_eq!(sse_delta_content(line).as_deref(), Some("Hello"));
        // role-only delta (first SSE frame) has no content.
        let role = r#"{"choices":[{"delta":{"role":"assistant"},"index":0}]}"#;
        assert_eq!(sse_delta_content(role), None);
    }

    #[test]
    fn sse_tolerates_pretty_printed_json() {
        // Not every OpenAI-compatible server emits compact JSON: one that
        // serialises with Python's json.dumps defaults puts a space after the
        // colon. Reading that as "no content" made every reply arrive empty.
        let spaced = r#"{"id": "x", "choices": [{"index": 0, "delta": {"content": "Hi!"}, "finish_reason": null}]}"#;
        assert_eq!(sse_delta_content(spaced).as_deref(), Some("Hi!"));
        // ...and the finish_reason probe must not depend on the spacing either.
        let null = r#"{"choices": [{"delta": {"role": "assistant"}, "finish_reason": null}]}"#;
        assert_eq!(json_str_field(null, "finish_reason"), None);
        let stop = r#"{"choices": [{"delta": {}, "finish_reason": "stop"}]}"#;
        assert_eq!(json_str_field(stop, "finish_reason").as_deref(), Some("stop"));
        // Whitespace and newlines inside a pretty-printed object.
        let wide = "{\"content\":\n    \"spread out\"}";
        assert_eq!(json_str_field(wide, "content").as_deref(), Some("spread out"));
        // A non-string value is not a string field.
        assert_eq!(json_str_field(r#"{"content": null}"#, "content"), None);
        assert_eq!(json_str_field(r#"{"content": 7}"#, "content"), None);
    }

    #[test]
    fn sse_decodes_unicode_and_escapes() {
        // OpenAI escapes accents and em-dashes; the diary answers in French.
        let line = r#"{"choices":[{"delta":{"content":"Déjà vu — oui"}}]}"#;
        assert_eq!(sse_delta_content(line).as_deref(), Some("Déjà vu — oui"));
        let nl = r#"{"choices":[{"delta":{"content":"line\nbreak"}}]}"#;
        assert_eq!(sse_delta_content(nl).as_deref(), Some("line\nbreak"));
    }

    #[test]
    fn base64_matches_known_vector() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    fn drain(events: Vec<Result<Event, String>>) -> Vec<Event> {
        events.into_iter().map(|e| e.unwrap()).collect()
    }

    #[test]
    fn parser_streams_prose_then_transcript() {
        let mut p = StreamParser::new(vec![]);
        assert!(p.advance("Hello", false).is_empty());
        let ev = drain(p.advance("Hello. Who wri", false));
        assert_eq!(ev, vec![Event::Ink("Hello.".into())]);
        let full = "Hello. Who writes to me? \u{2042} it rained all night";
        let ev = drain(p.advance(full, true));
        assert_eq!(
            ev,
            vec![
                // Raw slice: the inter-sentence space is preserved (no trim), so
                // accumulation reconstructs "Hello. Who writes to me?" exactly.
                Event::Ink(" Who writes to me?".into()),
                Event::Transcript("it rained all night".into())
            ]
        );
    }

    #[test]
    fn parser_routes_show_directive() {
        let mut p = StreamParser::new(vec![900, 800, 700]);
        // Directive still streaming in: no decision yet.
        assert!(p.advance("\u{27e6}sho", false).is_empty());
        let ev = drain(p.advance("\u{27e6}show:2\u{27e7}", false));
        assert_eq!(ev, vec![Event::Show(800)]);
        let full = "\u{27e6}show:2\u{27e7}\n\u{2042} show me the garden page";
        let ev = drain(p.advance(full, true));
        assert_eq!(ev, vec![Event::Transcript("show me the garden page".into())]);
    }

    #[test]
    fn parser_show_tolerates_spacing_and_case() {
        let mut p = StreamParser::new(vec![42]);
        let ev = drain(p.advance("  \u{27e6}Show: 1\u{27e7}", true));
        assert!(ev.contains(&Event::Show(42)), "{ev:?}");
    }

    #[test]
    fn parser_show_out_of_range_is_error() {
        let mut p = StreamParser::new(vec![42]);
        let ev = p.advance("\u{27e6}show:7\u{27e7}", true);
        assert!(ev[0].is_err());
    }

    #[test]
    fn parser_empty_reply_is_error() {
        let mut p = StreamParser::new(vec![]);
        let ev = p.advance("", true);
        assert!(ev[0].is_err());
    }

    #[test]
    fn parser_without_sentinel_still_flushes() {
        // Memory off (or model forgot the postscript): plain prose still works.
        let mut p = StreamParser::new(vec![]);
        let ev = drain(p.advance("A reply without postscript", true));
        assert_eq!(ev, vec![Event::Ink("A reply without postscript".into())]);
    }

    #[test]
    fn parser_leading_directive_conjures_and_takes_the_whole_body() {
        let mut p = StreamParser::new(vec![900, 800]);
        let full = "\u{27e6}show:2\u{27e7}\n\u{2042} show me the rain";
        let ev = drain(p.advance(full, true));
        assert_eq!(
            ev,
            vec![Event::Show(800), Event::Transcript("show me the rain".into())]
        );
    }

    #[test]
    fn parser_directive_after_prose_is_stripped_not_inked() {
        // A misbehaving model prefaces the directive with prose. We don't
        // honor it (that would need un-inking), but we must NOT render the
        // ⟦…⟧ as literal glyphs — strip it from the inked text.
        let mut p = StreamParser::new(vec![900, 800]);
        let full = "Of course, let me show you. \u{27e6}show:2\u{27e7}\n\u{2042} show me the rain";
        let ev = drain(p.advance(full, true));
        assert_eq!(
            ev,
            vec![
                Event::Ink("Of course, let me show you.".into()),
                Event::Transcript("show me the rain".into())
            ]
        );
        // The show glyphs never reached the writer.
        assert!(!ev.iter().any(|e| matches!(e, Event::Ink(s) if s.contains('\u{27e6}'))));
    }

    #[test]
    fn strip_directives_removes_spans() {
        // Whitespace is now preserved (Markdown needs it); only the ⟦…⟧ span goes.
        assert_eq!(strip_directives("a \u{27e6}show:1\u{27e7} b"), "a  b");
        assert_eq!(strip_directives("plain text"), "plain text");
        assert_eq!(strip_directives("tail \u{27e6}show:2"), "tail ");
    }

    #[test]
    fn json_quote_escapes_control_chars() {
        // A tabbed, multiline transcript must not produce raw C0 bytes.
        let q = json_quote("a\tb\r\nc\u{0007}d");
        assert_eq!(q, "\"a\\tb\\r\\nc\\u0007d\"");
        assert!(!q.chars().any(|c| (c as u32) < 0x20));
    }

    #[test]
    fn format_history_pairs_without_diary_framing() {
        let h = vec![("what is entropy".to_string(), "A measure of disorder.".to_string())];
        let s = format_history(&h);
        assert_eq!(
            s,
            "{\"role\":\"user\",\"content\":\"what is entropy\"},{\"role\":\"assistant\",\"content\":\"A measure of disorder.\"},"
        );
        assert!(!s.contains("earlier page"));
    }

    #[test]
    fn format_history_empty_is_empty() {
        assert_eq!(format_history(&[]), "");
    }

    #[test]
    fn temperature_defaults_when_unset() {
        assert_eq!(parse_temperature(None), Some(DEFAULT_TEMPERATURE));
        assert_eq!(DEFAULT_TEMPERATURE, 0.6);
    }

    #[test]
    fn temperature_off_omits_the_field() {
        for v in ["off", "none", "no", "", "  OFF  "] {
            assert_eq!(parse_temperature(Some(v.to_string())), None, "{v:?}");
        }
    }

    #[test]
    fn temperature_accepts_valid_range() {
        assert_eq!(parse_temperature(Some("0".into())), Some(0.0));
        assert_eq!(parse_temperature(Some("0.9".into())), Some(0.9));
        assert_eq!(parse_temperature(Some(" 1.5 ".into())), Some(1.5));
        assert_eq!(parse_temperature(Some("2".into())), Some(2.0));
    }

    #[test]
    fn temperature_falls_back_on_garbage_or_out_of_range() {
        // A typo must never make the model wildly random, nor fail the request.
        for v in ["abc", "-0.5", "2.1", "99", "NaN", "inf"] {
            assert_eq!(
                parse_temperature(Some(v.to_string())),
                Some(DEFAULT_TEMPERATURE),
                "{v:?}"
            );
        }
    }

    #[test]
    fn strip_draw_blocks_replaces_figure_with_placeholder() {
        let reply = "Here it is:\n```draw\ncanvas 400 300\ndisc 60 60 34\n```\nThat's the shape.";
        let s = strip_draw_blocks(reply);
        assert!(s.contains("[a diagram or drawing was drawn here]"));
        assert!(!s.contains("canvas 400 300"));
        assert!(!s.contains("disc 60 60 34"));
        assert!(s.contains("Here it is:") && s.contains("That's the shape."));
    }

    #[test]
    fn strip_draw_blocks_keeps_tables_and_code() {
        let reply = "```table\n| A | B |\n| 1 | 2 |\n```\n```python\nx = 1\n```";
        assert_eq!(strip_draw_blocks(reply), reply);
    }

    #[test]
    fn strip_draw_blocks_handles_several_and_unterminated() {
        let two = "a\n```draw\nline 0 0 1 1\n```\nb\n```diagram\ndot 5 5\n```\nc";
        let s = strip_draw_blocks(two);
        assert_eq!(s.matches("[a diagram or drawing was drawn here]").count(), 2);
        assert!(!s.contains("line 0 0 1 1") && !s.contains("dot 5 5"));
        // An unterminated fence consumes the rest rather than leaking commands.
        let open = "intro\n```draw\ncircle 1 1 1";
        let s2 = strip_draw_blocks(open);
        assert!(s2.contains("intro") && !s2.contains("circle 1 1 1"));
    }

    #[test]
    fn format_history_handles_multi_diagram_turns() {
        // An older turn with THREE figures collapses to three placeholders…
        let older = (
            "three figures".to_string(),
            "a\n```draw\ndot 1 1\n```\nb\n```draw\ndot 2 2\n```\nc\n```muse-draw\ndot 3 3\n```".to_string(),
        );
        // …while the newest turn keeps ALL of its figures editable.
        let newest = (
            "two more".to_string(),
            "x\n```draw\ncircle 9 9 9\n```\ny\n```diagram\nrect 1 2 3 4\n```".to_string(),
        );
        let s = format_history(&[older, newest]);
        assert_eq!(s.matches("[a diagram or drawing was drawn here]").count(), 3);
        assert!(!s.contains("dot 1 1") && !s.contains("dot 2 2") && !s.contains("dot 3 3"));
        assert!(s.contains("circle 9 9 9") && s.contains("rect 1 2 3 4"));
    }

    #[test]
    fn format_history_strips_old_diagrams_but_keeps_the_newest() {
        let older = ("draw a dot".to_string(), "Sure.\n```draw\ndot 1 1\n```".to_string());
        let newest = ("now a circle".to_string(), "Here.\n```draw\ncircle 2 2 5\n```".to_string());
        let s = format_history(&[older, newest]);
        // The older figure is summarized away…
        assert!(!s.contains("dot 1 1"));
        assert!(s.contains("[a diagram or drawing was drawn here]"));
        // …while the most recent one stays editable.
        assert!(s.contains("circle 2 2 5"));
    }

    #[test]
    fn json_str_field_decodes_unicode_and_surrogate_pairs() {
        // Literal \uXXXX escapes (as a provider actually sends them): an
        // accented char (é) and a surrogate pair for an emoji (😀).
        let line = "{\"content\":\"caf\\u00e9 \\ud83d\\ude00\"}";
        assert_eq!(json_str_field(line, "content").as_deref(), Some("caf\u{e9} \u{1f600}"));
        // A lone (unpaired) high surrogate becomes U+FFFD, not a dropped char.
        let lone = "{\"content\":\"x\\ud83dy\"}";
        assert_eq!(json_str_field(lone, "content").as_deref(), Some("x\u{FFFD}y"));
    }

    #[test]
    fn extract_assistant_text_decodes_escapes_on_pi_path() {
        // The pi decoder must now handle \uXXXX and surrogate pairs (previously
        // it emitted the literal escape, corrupting non-ASCII replies).
        let line = "{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"r\\u00e9sum\\u00e9 \\ud83d\\ude00\"}]}";
        assert_eq!(extract_assistant_text(line).as_deref(), Some("r\u{e9}sum\u{e9} \u{1f600}"));
    }
}
