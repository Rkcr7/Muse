<div align="center">

# 🖋️ Muse

### Write with the pen. Muse reads your page and writes back — in a flowing hand, with color, diagrams, and tables.

A conversational AI that lives on your **reMarkable Paper Pro**. No keyboard, no app switching, no glowing screen — just ink on paper. You write a question by hand; after a short pause the page drinks your ink and a thoughtful, beautifully typeset answer writes itself back.

<br>

![A handwritten question answered with prose and a diagram](docs/img/showcase-reply.png)

<br>

![Platform](https://img.shields.io/badge/device-reMarkable_Paper_Pro-black)
![Built with Rust](https://img.shields.io/badge/built_with-Rust-000000?logo=rust)
![Runs on remagic](https://img.shields.io/badge/runs_on-remagic-8A2BE2)
![License MIT](https://img.shields.io/badge/license-MIT-green)

</div>

---

## What Muse is

Muse turns the quietest device you own into a thinking partner. It's a **general assistant** — ask it to explain an idea, draft a note, plan a trip, work through some math, or sketch how something works — and it answers on the page in the same calm, paper-first way you already write.

It began as a fork of **[Riddle](https://github.com/MaximeRivest/riddle)** — the enchanted "diary that writes back" that first proved a pen-and-e-ink LLM could feel magical. That was the spark. Muse takes the idea somewhere new: a rewritten rendering pipeline, a **vector-diagram engine**, **native tables**, richer **color typesetting**, **on-device memory**, adaptive answer styles, and a great deal of e-ink craft underneath. Same soul — a page that answers you — reimagined into a full assistant.

---

## See it

Every image below is **real Muse output**, rendered by the app's own engine — the same way it appears on the tablet's color e-ink.

<table>
<tr>
<td width="50%" valign="top">

**Answers, richly typeset**

Headings, bold, lists and code are laid out and colored on the page — like a beautifully formatted study note, in a flowing hand.

![A comparison table rendered on the page](docs/img/showcase-table.png)

</td>
<td width="50%" valign="top">

**Tables that wrap and grow**

Real grids with shaded headers and dark, legible cells. A cell can hold a word or a whole sentence — it wraps and the row grows to fit.

![A decision tree with white labels on colored boxes](docs/img/showcase-diagram.png)

</td>
</tr>
<tr>
<td width="50%" valign="top">

**Diagrams that draw themselves**

When a picture explains it better, Muse composes a real vector figure — nodes, arrows, curves, filled shapes and labels — in color.

![A labeled water-cycle scene](docs/img/showcase-science.png)

</td>
<td width="50%" valign="top">

**Several visuals in one answer**

A reply can carry prose, a diagram *and* a table — each planned and drawn with full care, flowing across pages as needed.

![A family tree beside a birth-year table](docs/img/showcase-tree-table.png)

</td>
</tr>
</table>

> 📺 **Demo videos and on-device photos are coming** — this section will grow with real footage of Muse in use.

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
- The model emits a compact drawing language; Muse renders a **true vector figure** — lines, arrows, open/closed/filled polygons, bezier curves, circles, arcs, and centered text labels — in color.
- **Style adapts to the subject**: a precise *technical diagram* for structures and science, a clean *chart* for data, a friendly *illustration* for objects and art.
- Figures are **auto-cropped and composed** to sit tidily inside the answer.

### 🧮 Native tables
- A real grid with **auto-sized columns**, a **shaded header**, and **dark, legible** text.
- Cells **wrap and rows grow** — detailed multi-line answers stay just as readable as one-word values.

### 🧠 It remembers
- Finished pages — your strokes, a transcription, and the reply — are kept **entirely on the tablet**.
- Recent pages ride along with each turn, so a conversation actually holds together.
- Writing **"show me…"** can conjure a past page back in your own hand.

### ⚡ Made to feel instant
- Drives the e-ink panel directly through the vendor waveform engine (via **Quill**) for low-latency ink.
- **Undo** (a stroke, or a whole question-and-answer turn), **palm rejection**, multi-page replies, and a **power-button** that sleeps on a press and crispens the page on a double-press.

### 🔧 Yours to tune
Everything is configurable from a phone-friendly form (`remagic config muse`) — the model and endpoint, reply font and size, the full color palette (per-element hex), bold weights, memory, and whether diagrams are on. See **[Configuration](#configuration)**.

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

Muse builds from source in this repo (a Docker cross-toolchain does the work — you don't need a Rust setup). From the repo root, with the tablet plugged in over USB:

```sh
# 1. Cross-build the takeover binary + the display engine (Docker)
bash apps/muse/build/muse-build.sh apps/muse muse

# 2. Stage the AppLoad bundle
bash apps/muse/muse/scripts/make-bundle.sh

# 3. Push it to the tablet
remagic install apps/muse/muse/dist/muse

# 4. Make the app files executable on the device (the push strips the bits)
ssh root@10.11.99.1 'cd /home/root/xovi/exthome/appload/muse && chmod 755 muse *.sh libquill.so'
```

On the tablet: open **AppLoad → Reload**, and **Muse** appears.

> Once Muse ships in a remagic catalog, this becomes a single `remagic install muse` (and the on-tablet Store) — no computer needed.

### Step 3 — Add your model key

From your computer:

```sh
remagic config muse
```

This opens a settings form in your browser and prints a **QR code** — scan it to type on your phone. Paste your API key (`MUSE_OPENAI_KEY`) and, if you're not using OpenAI, the base URL and model. Full reference: [`muse/oracle.env.example`](muse/oracle.env.example).

Now open **Muse**, write a question with the pen, lift the pen, and wait a beat. It writes back.

---

## Configuration

Set from `remagic config muse` (or an `oracle.env` beside the binary). Every value is optional except the key; defaults are shown.

### Model backend

| Variable | What it does |
|---|---|
| `MUSE_OPENAI_KEY` | Your API key (**required** for the HTTP backend). |
| `MUSE_OPENAI_BASE` | Endpoint base URL. Default `https://api.openai.com/v1`. |
| `MUSE_OPENAI_MODEL` | Model id. Must be vision-capable. Default `gpt-4o-mini`. |
| `MUSE_OPENAI_REASONING` | `reasoning_effort` for reasoning models (`low`/`medium`/`high`). |
| `MUSE_OPENAI_MAX_TOKENS` | Reply cap; keep it roomy for thinking models. |

<details>
<summary><b>Example: Google Gemini (OpenAI-compatible)</b></summary>

```sh
MUSE_OPENAI_BASE=https://generativelanguage.googleapis.com/v1beta/openai
MUSE_OPENAI_MODEL=gemini-3.5-flash
MUSE_OPENAI_REASONING=low
```
</details>

### Appearance & behavior

| Variable | Default | What it does |
|---|---|---|
| `MUSE_COLORS` | `on` | Color palette on, or plain black everywhere. |
| `MUSE_DIAGRAMS` | `on` | Let Muse draw diagrams and tables, or reply in prose only. |
| `MUSE_REPLY_FONT` | Dancing Script | Any `.ttf` in the app's `fonts/` folder. |
| `MUSE_REPLY_PX` | `96` | Reply text size (24–200). |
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
bash apps/muse/build/muse-build.sh apps/muse muse   # cross-build (aarch64)
bash apps/muse/muse/scripts/make-bundle.sh          # stage dist/muse/
remagic install apps/muse/muse/dist/muse            # push to tablet
```

Run the unit tests with `cargo test` inside the same image, or off-device, render a reply to a PNG without a tablet:

```sh
muse --reply-test reply.md out.png     # a whole Markdown reply → image
muse --draw-test  figure.draw out.png  # a single ```draw block → image
```

(Those two modes produced every image in the gallery above.)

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

**MIT** — see [LICENSE](../../LICENSE). Muse installs and builds on third-party software under their own licenses and does not redistribute reMarkable's proprietary components.

## Disclaimer

Not affiliated with reMarkable. Developer mode and third-party software are used at your own risk. Muse avoids the bootloader and your encrypted data and is designed to be reversible, but you are responsible for your device.

<div align="center">
<br>
<sub>Made for the quietest device you own. ✍️</sub>
</div>
