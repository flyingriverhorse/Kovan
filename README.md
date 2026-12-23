<div align="center">

<img src="assets/banner.png" width="100%" alt="Kovan. Say it or write it. Your AI does it on your own Windows PC.">

<br>

**Give Claude Code, Codex, Copilot or a local model a mouse, a keyboard and a voice, and keep the last word.**

[![Check](../../actions/workflows/release.yml/badge.svg)](../../actions/workflows/release.yml)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-F2A81D?style=flat-square)](LICENSE)
[![Windows 10 and 11](https://img.shields.io/badge/Windows-10%20%7C%2011-F2A81D?style=flat-square)](#quick-start)
[![Written in Rust](https://img.shields.io/badge/written%20in-Rust-F2A81D?style=flat-square)](Cargo.toml)
[![Works as an MCP server](https://img.shields.io/badge/MCP-server-F2A81D?style=flat-square)](#let-other-agents-use-it)

**[Website](https://kovan.skyulf.com)** ·
**[Download](../../releases/latest)** ·
**[Quick start](#quick-start)** ·
**[You stay in charge](#you-stay-in-charge)** ·
**[Guide](docs/guide.md)** ·
**[Limits](#what-it-cannot-do)**

</div>

<br>

<img src="docs/images/main.png" width="100%" alt="Kovan's window: a job in the user's words, the steps the model took, and a card that asks before a file is written">

Kovan is a small Windows app. You write or say what you want done; the model you choose looks at the screen, reads
windows and web pages, clicks, types and runs commands until it is done. It uses **the AI you already have**: your signed-in
CLI or a model on your own machine. There is no Kovan account, no server of ours and no telemetry; it only asks
GitHub for a newer version when it opens, and you can turn that off.

## What it does

| It… | How |
|---|---|
| 🖱️ **uses your real programs** | Finds buttons and fields by name through Windows itself, and falls back to screenshots and the mouse where a program shows nothing |
| 🌐 **works on the web** | Drives a browser window of its own by the page's structure. Quicker and surer than clicking on pictures of pages |
| 🎙️ **talks with you** | Press a key anywhere or say *"Hey Kovan"*. English and Turkish, recognised and spoken entirely on your computer |
| 🪟 **works behind you** | Leaves your mouse, keyboard and front window alone while you go on with your own work |
| 🔁 **remembers jobs** | Save a job as a recipe. Run it by name, every morning at 9, or when a file arrives, a page changes or a program opens |
| 👀 **learns by watching** | Do it once yourself; Kovan turns what you did into a recipe |
| 🔑 **fills passwords, never shows them** | The model says which field; Kovan writes the value into the page. The model does not see it |
| 📄 **fills forms from documents** | Give it a PDF, a Word or Excel file or a photo. Every value is shown with the line it came from; what the document does not say stays empty |
| 🗂️ **shows bulk work first** | Moving, renaming or deleting many files: the whole list appears before anything is touched, you untick what should stay, and one click undoes it |
| 🔔 **stands watch** | *"Tell me when this render is done", "shut down when the download ends".* Your computer looks by itself; no model runs until it happens |
| 🤝 **asks a second model** | On risky steps another model of yours looks too. If the two agree you see a short note, if not you see why |
| 🧩 **serves other agents** | One command gives Claude Code, Codex or any MCP client the same hands, with the same approvals |

## See it

<table>
<tr>
<td width="50%"><img src="docs/images/models.png" alt="The menu of models, open"><br><sub><b>Any model you have.</b> The list comes from the CLI itself, so it is the one your account offers.</sub></td>
<td width="50%"><img src="docs/images/recipe.png" alt="The recipe editor: name, steps, and when it runs"><br><sub><b>Recipes.</b> A job with a name, its steps and when it should run. If the screen has changed, the model adapts.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/voice.png" alt="Voice settings: start talking, wake word, languages, microphone and ten voices"><br><sub><b>Voice.</b> Ten voices, a wake word and interruptions. Your voice never leaves the computer.</sub></td>
<td width="50%"><img src="docs/images/light.png" alt="Kovan in the light theme"><br><sub><b>Light or dark,</b> in English or Turkish.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/form.png" alt="A form about to be filled in: each value with the page and line of the invoice it came from"><br><sub><b>A form from a document.</b> Kovan looks for each value in the invoice itself; one it cannot find is marked red.</sub></td>
<td width="50%"><img src="docs/images/second.png" alt="An approval card where the second model objects: this deletes every PDF"><br><sub><b>A second opinion.</b> Another model read the step and says what is wrong with it.</sub></td>
</tr>
<tr>
<td width="50%"><img src="docs/images/plan.png" alt="The list of files to be moved, renamed and deleted, each with a tick"><br><sub><b>The list first.</b> Every file, where it goes and what it will be called. Nothing is overwritten.</sub></td>
<td width="50%"><img src="docs/images/lookout.png" alt="Setting up a lookout: what to wait for, the place on the screen, what to do then"><br><sub><b>A lookout.</b> Draw the place, choose what to wait for and what happens then.</sub></td>
</tr>
</table>

<sub>The pictures show the app with a scripted test model.</sub>

## Quick start

1. **[Download the latest `Kovan-x.y.z.zip`](../../releases/latest)** and unpack it anywhere. There is no installer.
   Kovan is not signed yet, so Windows may warn you the first time: choose *More info > Run anyway*.
2. Have one of these ready:

   | Model | What you need |
   |---|---|
   | Claude Code, Codex, GitHub Copilot CLI, agy | The CLI installed and signed in. Kovan finds it |
   | Ollama, LM Studio, llama.cpp, OpenRouter… | Its address in *Settings > Models* |

3. Open **`kovan.exe`** and write a job:

   > *Find this month's invoices in Downloads, move them to Documents\Invoices and tell me the total.*

To talk instead, press the microphone or **Ctrl+Shift+Space**. The first time, Kovan offers to download the voice
models (about 690 MB; 574 MB more to use an NVIDIA card). On *Automatic*, the CLIs are tried in turn, and if one cannot
finish the next goes on from there.

`Test.cmd` checks everything on your computer without contacting a model.

## You stay in charge

A program that can click anything has to be easy to stop and hard to fool.

- **It asks first.** Commands, writing files, and buttons such as *Delete*, *Send* or *Pay* wait for your yes. Choose
  between *Ask every step*, *Balanced* and *Full auto*; destructive commands are asked even then.
- **It cannot approve itself.** The model cannot click or type in Kovan's own window, and its CLI's own tools are switched off:
  every step goes through Kovan.
- **Two models can have to agree.** With a *second opinion* on, even *Full auto* goes on only where the other model agrees;
  where it objects, you are asked.
- **You can always stop it.** <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F9</kbd> ends the job and everything it started,
  whichever window is in front.
- **You can see it.** A soft light on the edges of the screen shows when Kovan works, waits for you or watches you.
  Beside a program that fills the screen it stays readable at the right edge.
- **It is on record.** Every step is logged on your computer. Of typed text only the length is kept.
- **CAPTCHAs are yours.** Kovan shows you the check, waits, and goes on once you are through. It never solves one.

> [!IMPORTANT]
> The permission system is a careful filter, not a guarantee, and text on a page may try to trick any model.
> Do not use *Full auto* with pages you do not trust.

**Where your data goes:** screenshots, documents and the text that is read go to the provider of the model you choose, as with any use of
that model. With a local model they stay on your computer. Your voice always does.

## Let other agents use it

Kovan is also an MCP server. Turn it on in *Settings > Other agents*, then:

```powershell
claude mcp add --scope user kovan -- "C:\path\kovan-cli.exe" mcp
codex mcp add kovan -- "C:\path\kovan-cli.exe" mcp
copilot mcp add kovan -- "C:\path\kovan-cli.exe" mcp
```

Approvals and Stop stay in Kovan's window. From a terminal, `kovan-cli run --engine claude "..."` does a job without the window.

## What it cannot do

- Administrator prompts (UAC), the lock screen and programs that run as administrator are out of reach.
- Some programs show nothing to Windows but a picture. Kovan then works from screenshots, which is slower and less sure.
- Kovan is young. Expect rough edges, and please [report them](../../issues).

The full list is in the [guide](docs/guide.md#known-limits).

## Build it yourself

With [Rust](https://rustup.rs) on Windows:

```powershell
cargo build --release               # kovan.exe and kovan-cli.exe
cd voice; cargo build --release     # kovan-voice.exe
```

Every pull request is built and tested on Windows by itself, and its package can be downloaded from the check. A map of
the code and how releases are made are in the [guide](docs/guide.md#building).

## License

Copyright 2026 Murat H. Unsal. Free software under the [GNU AGPL, version 3 or later](LICENSE).
The voice models are downloaded from their makers and keep [their own licenses](docs/guide.md#thanks).

<div align="center">
<br>
<sub><b>Kovan</b> is Turkish for <i>beehive</i>. From the maker of <a href="https://github.com/flyingriverhorse/Koloni">KOLONİ</a>, where the bees work on code.</sub>
</div>
