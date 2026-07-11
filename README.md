<div align="center">

<img src="docs/img/logo.png" alt="Muse" width="220" />

# Muse

### Write with the pen. Muse reads your page and writes back — in a flowing hand, with color, diagrams, and tables.

A conversational AI that lives on your **reMarkable Paper Pro**. No keyboard, no app switching, no glowing screen — just ink on paper. You write a question by hand; after a short pause the page drinks your ink and a thoughtful, beautifully typeset answer writes itself back.

<br>

![Platform](https://img.shields.io/badge/device-reMarkable_Paper_Pro-black)
![Built with Rust](https://img.shields.io/badge/built_with-Rust-000000?logo=rust)
![Runs on remagic](https://img.shields.io/badge/runs_on-remagic-8A2BE2)
![License GPLv3](https://img.shields.io/badge/license-GPLv3-green)

</div>

---

## What Muse is

Muse turns the quietest device you own into a thinking partner. It's a **general assistant** — ask it to explain an idea, draft a note, plan a trip, work through some math, or sketch how something works — and it answers on the page in the same calm, paper-first way you already write.

It began as a fork of **[Riddle](https://github.com/MaximeRivest/riddle)** — the enchanted "diary that writes back" that first proved a pen-and-e-ink LLM could feel magical. That was the spark. Muse takes the idea somewhere new: a rewritten rendering pipeline, a **vector-diagram engine**, **native tables**, richer **color typesetting**, **on-device memory**, adaptive answer styles, and a great deal of e-ink craft underneath. Same soul — a page that answers you — reimagined into a full assistant.

---

## Contents

- [Gallery — see it in action](#gallery--see-it-in-action)
- [Features](#features)
- [The interface & controls](#the-interface--controls)
- [Requirements](#requirements)
- [Install](#install)
  - [Step 1 — Get remagic on your tablet](#step-1--get-remagic-on-your-tablet)
  - [Step 2 — Install Muse](#step-2--install-muse)
  - [Step 3 — Add your model key](#step-3--add-your-model-key)
- [Configuration](#configuration)
  - [Getting an API key and a model](#getting-an-api-key-and-a-model)
- [How it works](#how-it-works)
- [Build from source](#build-from-source)
- [Lineage & credits](#lineage--credits)
- [License](#license)

---

## Gallery — see it in action

> Every picture below is a **real photo of the tablet** — Muse's own reply, handwritten back onto e-ink. Nothing here is a mockup or a screenshot from another screen. You write a question with the pen; this is what writes itself back.

### ✍️ You ask by hand — it answers on the page

Write anything, anywhere on the sheet. Muse reads your ink, thinks, and replies in a flowing hand with colour, structure, and — when it helps — a drawing.

<table>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-question-handwritten.jpg" width="100%"><br>
<sub><b>Your question, in your own hand</b><br>“Can you give me a detailed comparison table b/w RAM &amp; ROM &amp; also CPU &amp; GPU” — read straight off the page.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-diagram-palindrome.jpg" width="100%"><br>
<sub><b>…and the answer writes itself back</b><br>A definition, a YES/NO diagram, and (over the next pages) working Python.</sub>
</td>
</tr>
</table>

### 📐 It explains ideas with diagrams

Ask how something works and Muse reasons it out *visually* — data structures, algorithms, mechanisms, processes — laying out the parts and the flow between them.

<table>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-diagram-binary-search.jpg" width="100%"><br>
<sub><b>Binary search, step by step</b><br>The search window narrows — low / mid / high — until the target is found.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-diagram-merge-sort.jpg" width="100%"><br>
<sub><b>Merge sort as a divide-and-conquer tree</b><br>Split down to single elements, then merge back up in order.</sub>
</td>
</tr>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-diagram-bucket-sort.jpg" width="100%"><br>
<sub><b>Bucket sort — scatter, sort, gather</b><br>Values distributed into buckets, each sorted, then concatenated.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-diagram-cpu-gpu-ram-rom.jpg" width="100%"><br>
<sub><b>How a computer's parts talk</b><br>CPU, GPU, RAM and ROM around the system bus.</sub>
</td>
</tr>
</table>

### 🧮 It builds real tables and charts

Comparisons, spec sheets and data come back as proper ruled grids and labelled charts — not walls of text.

<table>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-table-ram-vs-rom.jpg" width="100%"><br>
<sub><b>RAM vs. ROM</b><br>A clean comparison table with a shaded header and wrapped cells.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-table-cpu-vs-gpu.jpg" width="100%"><br>
<sub><b>CPU vs. GPU</b><br>Every row legible, sized to fit — no cramming, no shrinking.</sub>
</td>
</tr>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-chart-population.jpg" width="100%"><br>
<sub><b>A labelled bar chart</b><br>Each bar carries its value, paired with a data table below.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-table-sort-comparison.jpg" width="100%"><br>
<sub><b>Summary comparison</b><br>Merge sort vs. bucket sort across strategy, complexity and use.</sub>
</td>
</tr>
</table>

### ✍️ Long answers, beautifully typeset

Even a page of pure prose reads like a printed textbook — coloured headings, highlighted key terms, clean numbered steps, in a warm handwriting face.

<table>
<tr>
<td width="33%" align="center" valign="top">
<img src="docs/img/gallery-explainer-sorting-intro.jpg" width="100%"><br>
<sub><b>Coloured headings &amp; key terms</b></sub>
</td>
<td width="33%" align="center" valign="top">
<img src="docs/img/gallery-explainer-palindrome-steps.jpg" width="100%"><br>
<sub><b>Clear numbered steps</b></sub>
</td>
<td width="33%" align="center" valign="top">
<img src="docs/img/gallery-explainer-bucket-sort.jpg" width="100%"><br>
<sub><b>Definitions that read easily</b></sub>
</td>
</tr>
</table>

### 💻 It writes code — syntax-highlighted

Fenced code comes back in a monospace hand with keywords, strings and numbers coloured and a rule down the side — the full solution, and the neat one-liner too.

<table>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-code-palindrome.jpg" width="100%"><br>
<sub><b>The full implementation</b><br>Highlighted Python, exactly as it would print.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-code-palindrome-oneliner.jpg" width="100%"><br>
<sub><b>…and the clever shortcut</b><br>The same problem in a single, explained line.</sub>
</td>
</tr>
</table>

### 🎨 It illustrates — and refines on request

Ask for a picture and Muse draws a friendly, coloured illustration — no labels, just a drawing. Then keep the conversation going: *“add a cat beside it.”* It isn't only for fun, either — ask for a flag, a classroom board, or a fresh piece of fruit and it obliges.

<table>
<tr>
<td width="33%" align="center" valign="top">
<img src="docs/img/gallery-illustration-cat.jpg" width="100%"><br>
<sub><b>A cat for a child</b></sub>
</td>
<td width="33%" align="center" valign="top">
<img src="docs/img/gallery-illustration-dog-and-cat.jpg" width="100%"><br>
<sub><b>“…now add a cat beside it”</b></sub>
</td>
<td width="33%" align="center" valign="top">
<img src="docs/img/gallery-illustration-mario.jpg" width="100%"><br>
<sub><b>A familiar face</b></sub>
</td>
</tr>
<tr>
<td width="33%" align="center" valign="top">
<img src="docs/img/gallery-illustration-india-flag.jpg" width="100%"><br>
<sub><b>The Tiranga, to scale</b></sub>
</td>
<td width="33%" align="center" valign="top">
<img src="docs/img/gallery-illustration-apple.jpg" width="100%"><br>
<sub><b>A glossy red apple</b></sub>
</td>
<td width="33%" align="center" valign="top">
<img src="docs/img/gallery-illustration-blackboard.jpg" width="100%"><br>
<sub><b>A parent-teacher meeting board</b></sub>
</td>
</tr>
</table>

### 🖇️ One answer, many forms

A single reply can weave prose, a **labelled infographic**, a **table** and a **diagram** together — whatever explains the idea best.

<table>
<tr>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-infographic-fish-anatomy.jpg" width="100%"><br>
<sub><b>A labelled infographic</b><br>Fish anatomy, with leader lines to each external feature.</sub>
</td>
<td width="50%" align="center" valign="top">
<img src="docs/img/gallery-diagram-cpu-gpu-tpu.jpg" width="100%"><br>
<sub><b>Table + concept diagram in one</b><br>CPU, GPU and TPU — compared, then drawn.</sub>
</td>
</tr>
</table>

### 📁 A real chat history, on paper

Every conversation is saved on the tablet. Open the **Chats** drawer to reopen a past thread in your own hand, or start fresh.

<div align="center">
<img src="docs/img/gallery-interface-chats.jpg" width="52%"><br>
<sub><b>The Chats drawer</b> — tap to reopen, swipe to delete. It all lives on the device.</sub>
</div>

---

## Features

### 🗣️ A real conversation, by hand
- **General assistant** — cooking, writing, planning, ideas, facts, history, math, everyday life. Not a coding tool; it only writes code when you actually ask for it.
- **It reads your page** — your pen strokes are sent as an image, so it understands exactly what you wrote, diagrams and all.
- **Follows the thread** — "why?", "shorter", "give an example" build on what was already said.
- **Streams as it thinks** — the reply inks in sentence by sentence, so writing begins seconds before the model has finished.
- **Calibrated depth** — a quick question gets a quick answer; "teach me X" earns a full, well-structured explanation.

### 🎨 Written back in a beautiful hand
- Replies are **typeset in a flowing script font** on the color panel — not a terminal dump.
- **Color hierarchy**: `#`/`##`/`###` headings, list markers, **bold**, and `inline code` each render in their own color.
- **Syntax-highlighted code** blocks (keywords, strings, numbers, functions, comments).
- Every colour, the reply font, and text size are **yours to change**.

### 📐 A vector-diagram engine
- The model emits a compact drawing language; Muse renders a **true vector figure** — lines, arrows with solid heads, polygons, bezier curves, circles, ellipses, arcs, rounded rectangles, **real pie slices**, dashed strokes, and centered text labels — in color.
- **Sharp or smooth, by choice.** `fillpoly` gives crisp faceted shapes (low-poly, paper-cut, a faceted gem); `fillcurve` gives flowing organic silhouettes (an apple, a leaf, a swan). Ask for a geometric look and you get one.
- **Style adapts to the subject**: a precise *technical diagram* for structures and science, a clean *chart* for data, a friendly *illustration* for objects and art.
- **Labels always win.** Every label is painted after the shapes and ringed with a contrasting halo, so no edge, arrow or fill can ever swallow it — whatever order the model drew things in.
- **Colors that survive e-ink.** A 27-color natural palette, soft-proofed through reMarkable's own ICC profile. A *fill* is an area, so it dithers and can be any color — a true red apple, brown bark, a navy sea. A thin *line* cannot dither, so a color too pale to read is darkened along its own hue (a yellow line draws as dark gold) instead of vanishing.
- Figures are **auto-cropped and composed** to sit tidily inside the answer — label widths included, so a long callout is never shaved off the edge.

### 🧮 Native tables
- A real grid with **auto-sized columns**, a **shaded header**, and **dark, legible** text.
- Cells **wrap and rows grow** — detailed multi-line answers stay just as readable as one-word values.

### 🧠 It remembers
- Finished pages — your strokes, a transcription, and the reply — are kept **entirely on the tablet**.
- Recent pages ride along with each turn, so a conversation actually holds together.
- **The context stays lean.** A figure's drawing commands are pure rendering, so older turns carry only a `[a diagram or drawing was drawn here]` note instead of hundreds of lines of coordinates — while the **most recent** figure is kept intact, so "make that node red" still works. Tables and code are always kept in full: their contents are part of the answer.
- Writing **"show me…"** can conjure a past page back in your own hand.

### ⚡ Made to feel instant & reliable
- Drives the e-ink panel directly through the vendor waveform engine (via **Quill**) for low-latency ink — not the usual full-screen UI refresh.
- **Multi-page replies** flow across pages automatically; long answers just keep going.
- **Auto-retry** — a transient network or model hiccup is silently retried before you ever see a "couldn't reach the model" note.
- **Palm rejection** — only a single, deliberate finger counts as a gesture; a resting palm is ignored.

### 🔧 Yours to tune
Everything is configurable from a phone-friendly form (`remagic config muse`) — the model and endpoint, reply font and size, the full color palette (per-element hex), bold weights, memory depth, and whether diagrams are on. See **[Configuration](#configuration)**.

---

## The interface & controls

Muse is a **full-screen, paper-first** app: a slim bar on top, your page below, and everything driven by the **pen**, **finger gestures**, and the **power button** — no keyboard.

### The top bar

A slim bar sits across the top at all times:

| Control | What it does |
|---|---|
| **Muse** (left) | The wordmark. Also your home — you're on the live writing page. |
| **page indicator** (center) | Shows `current / total` while you're browsing saved pages. |
| **Undo** | Rubs out your **last pen stroke**; once there are no strokes left, it rolls back the **whole last turn** — removing your question *and* its answer together. |
| **+ New** | Starts a fresh conversation (the current one is saved to Chats). |
| **☰** (three bars, right) | Opens the **Chats** drawer. |

### The Chats drawer

Tap **☰** to slide open a panel of your saved conversations, **newest first**:

- **Tap a row** (on its left) to reopen that conversation — it re-renders in full, with a small **drawn pencil** marking each of *your* questions in a warm sepia.
- **Tap "Delete"** (right side of a row) to remove that chat.
- Long lists **paginate**: **`^ Newer`** and **`v More`** at the bottom, with a page counter.
- **Tap to the far right / re-tap** to close and return to your page.

### Reading & page navigation

- **Swipe left / right** with one finger to flip to the **next / previous** page of the current conversation.
- While browsing, a **bottom scrubber** appears — a track with a marker and `current / total`; **tap anywhere on it to jump** straight to a page.
- Replies that overrun a page continue on the next; you just swipe through them.

### Gestures & buttons — the full list

| Do this | Get this |
|---|---|
| **Write** with the pen below the bar, then **lift and pause** | The page commits and is sent; the answer **streams back in ink** |
| **Short swipe** ← / → (one finger) | Next / previous page |
| **Long, deliberate swipe** ← (one finger) | Start a **new page** (kept intentional, so a stray flick won't do it) |
| **Tap** (one finger) | Press a bar control, a chat row, or the scrubber |
| **Five-finger tap** (a flat, whole-hand tap works) | Quit Muse back to the launcher |
| **Power — single press** | Sleep (a "the diary sleeps" page shows, then it suspends) |
| **Power — double press** (within ~0.8 s) | **Crispen** — a full color refresh that develops the page's true colors |

> On the color panel, streaming ink first appears in fast grayscale, then a color-refresh pass develops the real hues — the **double-press** triggers that pass on demand.

---

## Requirements

- A **reMarkable Paper Pro** (i.MX8MM / aarch64 — Ferrari / Chiappa / Tatsu). *Not* the reMarkable 1 or 2.
- **remagic** installed on the tablet (developer mode + the AppLoad launcher). Muse is an AppLoad app and runs on that platform.
- An **API key** for any OpenAI-compatible, **vision-capable** model (OpenAI, Google Gemini via its OpenAI-compatible endpoint, OpenRouter, a local server, …). Muse sends the page as an image, so the model must be able to see.

---

## Install

### Step 1 — Get remagic on your tablet

Muse runs on the **remagic** platform (xovi + AppLoad). If you haven't set it up yet, do that first — it's one command:

**→ [github.com/MaximeRivest/remagic](https://github.com/MaximeRivest/remagic)**

That turns on developer mode, installs the AppLoad launcher, and gives you the `remagic` CLI on your computer.

### Step 2 — Install Muse

> **Pointing to your tablet:** `remagic` finds it automatically — over the **USB** cable (address `10.11.99.1`) or over **Wi-Fi** once you've run `remagic wifi on`. To force a specific address, prefix any command with `remagic -host <ip> …`.

Two ways: the **prebuilt release** (easiest, no compiler) or a **source build**.

#### Option A — Prebuilt release (no Docker) ✅ recommended

1. Download **`muse-<version>.zip`** from the [**Releases**](https://github.com/Rkcr7/Muse/releases/latest) page and unzip it — you get a `muse/` folder.
2. With the tablet connected, push that folder into AppLoad:
   ```sh
   remagic install ./muse
   ```
3. On the tablet: open **AppLoad → Reload → Muse**.

That's it — Muse **restores its own executable bits on launch**, so there's no manual `chmod` step.

#### Option B — Build from source

For the latest code or your own changes. Note this **differs from a catalog app like Riddle** — Riddle is prebuilt (`remagic install riddle`), whereas here you compile Muse yourself (Docker does the work, so no Rust setup) and push it. From the repo root, tablet connected:

```sh
bash build/muse-build.sh . muse         # cross-build (Docker)
bash muse/scripts/make-bundle.sh        # stage muse/dist/
remagic install muse/dist/muse          # push to the tablet
```

Then **AppLoad → Reload → Muse**.

> When Muse lands in a remagic catalog, installing becomes a single `remagic install muse` (and the on-tablet Store) — no computer needed.

### Step 3 — Add your model key

From your computer:

```sh
remagic config muse
```

This opens a settings form in your browser and prints a **QR code** — scan it to type on your phone. Paste your API key (`MUSE_OPENAI_KEY`). **Muse defaults to Google Gemini** (`gemini-3.5-flash`, medium effort), so a **Gemini key is all you need**; to use OpenAI / OpenRouter / a local server instead, also set the base URL and model. Full reference: [`muse/oracle.env.example`](muse/oracle.env.example).

Now open **Muse**, write a question with the pen, lift the pen, and wait a beat. It writes back.

### Quitting Muse (and if it ever gets stuck)

Muse is a **full-takeover** app — while it's open it takes over the whole screen (the normal reMarkable UI is paused). To leave it:

- **Tap the screen with all five fingers at once** (a flat, whole-hand tap works) → Muse closes and the normal UI comes back.
- **Power button — single press** puts the tablet to sleep as usual.

> **Escape hatch — if the screen ever wedges:** you're not stuck. From your computer, with the tablet connected, run:
> ```sh
> ssh root@10.11.99.1 'systemctl start xochitl'
> ```
> That restarts the normal reMarkable UI immediately. (Muse also restores it automatically on exit, and a watchdog brings it back even if the app is force-killed — this is just the manual fallback.)

---

## Configuration

Set from `remagic config muse` (or an `oracle.env` beside the binary). Every value is optional except the key; defaults are shown.

Run it on your computer and it spins up a **phone-friendly settings form** and a QR code — scan it to fill everything in from your phone. There's a *lot* you can tune here: the model & endpoint, reasoning effort, token cap, temperature, the reply/code fonts and text size, the full per-element color palette, memory depth, pen thickness, streaming speed, and more.

<table>
<tr>
<td width="42%" align="center" valign="top">
<img src="docs/img/config-launch.png" width="100%"><br>
<sub><b><code>remagic config muse</code></b><br>opens the form + a QR to fill it from your phone.</sub>
</td>
<td width="58%" align="center" valign="top">
<img src="docs/img/config-form.png" width="100%"><br>
<sub><b>The settings form</b><br>model, key, endpoint, reasoning, tokens, temperature… and much more further down. Your key is stored only on the tablet.</sub>
</td>
</tr>
</table>

> **Set it once — it's saved.** When you finish the form, `remagic config muse` writes your settings to **`oracle.env`** next to the app on the tablet. That file **persists across reboots**, and it is **not** overwritten when you update or reinstall Muse (updates only ship `oracle.env.example`, never your real file). So you enter your key and model **once**; change anything later by re-running `remagic config muse`.

### Getting an API key and a model

Muse works with any provider that speaks the OpenAI **chat-completions** API and offers a **vision-capable** model — it sends your page as an image, so the model *must* be able to see. Pick a provider, create a key, and note the model id:

| Provider | Create a key | Find model ids | Example model |
|---|---|---|---|
| **OpenAI** | [platform.openai.com/api-keys](https://platform.openai.com/api-keys) | [platform.openai.com/docs/models](https://platform.openai.com/docs/models) | `gpt-4o-mini`, `gpt-4o` |
| **Google Gemini** | [aistudio.google.com/apikey](https://aistudio.google.com/apikey) | [ai.google.dev — models](https://ai.google.dev/gemini-api/docs/models) | `gemini-2.5-flash` |
| **OpenRouter** | [openrouter.ai/keys](https://openrouter.ai/keys) | [openrouter.ai/models](https://openrouter.ai/models) *(filter: Vision)* | `openai/gpt-4o-mini` |

You give `remagic config muse` up to three things:

1. **`MUSE_OPENAI_KEY`** — the key you created (**required**).
2. **`MUSE_OPENAI_BASE`** — the endpoint URL — *only if you're not using Gemini* (the default).
3. **`MUSE_OPENAI_MODEL`** — the model id — *only to pick a different model*.

> ⭐ **Muse defaults to Google Gemini.** If you use a **Gemini key**, just paste the key and you're done — the base URL, model (`gemini-3.5-flash`), and effort (`medium`) are already set for you. Use the base/model fields only to switch to OpenAI, OpenRouter, etc.

#### 👍 The default: Google Gemini Flash

Gemini's Flash models are fast, cheap, genuinely smart, and see images well — a great fit for the pen-and-pause loop, which is why Muse uses them out of the box. Both use the OpenAI-compatible endpoint below and **medium** thinking:

| Goal | `MUSE_OPENAI_MODEL` | `MUSE_OPENAI_REASONING` |
|---|---|---|
| **Balanced** — fast *and* intelligent (recommended) | `gemini-3.5-flash` | `medium` |
| **Ultra-fast** — snappiest ink, lightest model | `gemini-3.1-flash-lite` | `medium` |

```sh
MUSE_OPENAI_BASE=https://generativelanguage.googleapis.com/v1beta/openai
MUSE_OPENAI_MODEL=gemini-3.5-flash     # or gemini-3.1-flash-lite for ultra-fast
MUSE_OPENAI_REASONING=medium
```

> **Tip:** a smaller "flash / mini / lite" vision model keeps the ink flowing quickly and costs little; reach for a bigger model only when you want deeper answers. Whatever you pick, confirm it lists **vision / image input** support.

### Model backend

| Variable | What it does |
|---|---|
| `MUSE_OPENAI_KEY` | Your API key (**required** for the HTTP backend). |
| `MUSE_OPENAI_BASE` | Endpoint base URL. Default `…/v1beta/openai` (**Google Gemini**). |
| `MUSE_OPENAI_MODEL` | Model id. Must be vision-capable. Default `gemini-3.5-flash`. |
| `MUSE_OPENAI_REASONING` | `reasoning_effort`. Default `medium`; `low`/`high`, or `off` to omit. |
| `MUSE_OPENAI_MAX_TOKENS` | Reply cap. Default `16000` — roomy, so long multi-figure answers are never truncated. |
| `MUSE_OPENAI_TEMPERATURE` | Sampling randomness `0.0`–`2.0`. Default `0.6` (steadier diagram coordinates); `off` omits the field. |

<details>
<summary><b>Example: Google Gemini (OpenAI-compatible)</b></summary>

```sh
MUSE_OPENAI_BASE=https://generativelanguage.googleapis.com/v1beta/openai
MUSE_OPENAI_MODEL=gemini-3.5-flash     # balanced; gemini-3.1-flash-lite for ultra-fast
MUSE_OPENAI_REASONING=medium
```

See **[The default: Google Gemini Flash](#-the-default-google-gemini-flash)** above.
</details>

### Appearance & behavior

| Variable | Default | What it does |
|---|---|---|
| `MUSE_COLORS` | `on` | Color palette on, or plain black everywhere. |
| `MUSE_DIAGRAMS` | `on` | Let Muse draw diagrams and tables, or reply in prose only. |
| `MUSE_REPLY_FONT` | `Kalam-Regular.ttf` | Reply handwriting face — any `.ttf` in the app's `fonts/` folder. |
| `MUSE_REPLY_PX` | `84` | Reply text size (24–200). |
| `MUSE_BOLD_TEXT` | `on` | Heavier, darker-reading body prose. |
| `MUSE_BOLD_TOKENS` | `on` | Heavier, punchier syntax-colored code. |
| `MUSE_STREAM_MS` | `25` | Per-line reveal delay as the reply inks in (0 = instant). |
| `MUSE_PEN_MIN` | `2` | Ink radius (px) at the lightest touch. A stroke is `2r+1` px wide. |
| `MUSE_PEN_MAX` | `3` | Ink radius (px) at full pressure — how much the stroke thickens as you press. |
| `MUSE_MEMORY` | `on` | Remember finished pages on-device and carry recent ones into replies. |
| `MUSE_EXTRA_INSTRUCTIONS` | — | Standing instructions ("always answer in Hindi", "be concise"). |

The full palette (per-element hex colors for headings, code, bold, bullets, …) and the rest of the knobs are documented in **[`muse/oracle.env.example`](muse/oracle.env.example)**.

---

## How it works

```
   your pen ──▶ page image ──▶ model (OpenAI-compatible, vision) ──▶ streamed reply
                                                                          │
   color e-ink panel ◀── Quill (vendor waveform engine) ◀── typeset + diagrams + tables
```

- **Full-takeover rendering.** While Muse is open it takes over the display and drives the Gallery 3 color panel directly through the vendor waveform engine (via **Quill**), for instant ink instead of the usual UI refresh.
- **Typesetting.** Replies are parsed as lightweight Markdown and laid out in a script font with a colored hierarchy; code is syntax-highlighted; ` ```draw ` blocks become vector figures and ` ```table ` blocks become grids.
- **On-device memory.** Finished pages are compressed and stored locally; recent turns are sent with each request so the conversation coheres. Nothing about your notebook leaves the tablet except the single page you're asking about.
- **Two backends.** An OpenAI-compatible HTTP client (pure-Rust TLS, self-contained) or a resident `pi` process — chosen at startup by whether `MUSE_OPENAI_KEY` is set.

Module map lives in [`muse/src/`](muse/src) — `main.rs` (state machine), `oracle.rs` (the model + prompts), `markdown.rs` / `typeset.rs` (layout), `diagram.rs` (the vector + table engine), `notebook.rs` / `memory.rs` (pages + memory), and the `quill/` display host.

---

## Build from source

The one dependency is Docker (it holds the reMarkable cross-toolchain). The loop:

```sh
bash build/muse-build.sh . muse         # cross-build (aarch64)
bash muse/scripts/make-bundle.sh        # stage muse/dist/
remagic install muse/dist/muse          # push to tablet
```

Run the unit tests with `cargo test` inside the same image, or off-device, render a reply to a PNG without a tablet:

```sh
muse --reply-test reply.md out.png     # a whole Markdown reply → image
muse --draw-test  figure.draw out.png  # a single ```draw block → image
```

(Both render the app's real output to an image without a tablet — handy for testing layout, diagrams, and tables.)

---

## Lineage & credits

Muse stands on the shoulders of people who opened this device up and made it delightful. Please go star their work.

- **[Riddle](https://github.com/MaximeRivest/riddle)** by **[Maxime Rivest](https://github.com/MaximeRivest)** — the enchanted diary that started it all. Muse is a reimagining of that original spark; the "write and it writes back" magic is his idea.
- **[remagic](https://github.com/MaximeRivest/remagic)** by **Maxime Rivest** — the one-command platform (developer mode, AppLoad, the CLI and Store) that Muse installs onto and runs within.
- **[xovi](https://github.com/asivery/xovi)** & **[rm-appload](https://github.com/asivery/rm-appload)** by **asivery** — the function-hooking loader and app host underneath.
- **[xovi-tripletap](https://github.com/rmitchellscott/xovi-tripletap)** by **rmitchellscott** — power-button persistence.

And, of course, **reMarkable** for the extraordinary paper-like device.

---

## License

**GPLv3** — see [LICENSE](LICENSE).

Muse draws through **Quill**, whose framebuffer layer (`quill/src/epfb.cpp`, `epframebuffer.h`) is **derived from [epfb-re](https://github.com/asivery) by asivery**, licensed under the **GNU General Public License v3.0**. Because `libquill.so` is built from that code and Muse links it, the whole combined work is distributed under **GPLv3** — see [`quill/NOTICE`](quill/NOTICE) for the attribution. The complete corresponding source is this repository. Muse does not redistribute reMarkable's proprietary components.

## Disclaimer

Not affiliated with reMarkable. Developer mode and third-party software are used at your own risk. Muse avoids the bootloader and your encrypted data and is designed to be reversible, but you are responsible for your device.

<div align="center">
<br>
<sub>Made for the quietest device you own. ✍️</sub>
</div>
