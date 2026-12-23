# Kovan: the guide

What Kovan does, setting by setting. The short version is in the [README](../README.md).

- [Using it](#using-it)
- [Web pages](#web-pages)
- [Working behind you](#working-behind-you)
- [Recipes](#recipes)
- [Voice](#voice)
- [Updates](#updates)
- [Testing it on your computer](#testing-it-on-your-computer)
- [Giving Kovan to other agents (MCP)](#giving-kovan-to-other-agents-mcp)
- [Permissions](#permissions)
- [If Kovan does not open](#if-kovan-does-not-open)
- [Known limits](#known-limits)
- [Command line](#command-line)
- [Building](#building)

## Using it

1. Keep the files of this folder together: `kovan-cli.exe` carries the tools, `kovan-voice.exe` and the two `.dll` files the voice.
2. Open `kovan.exe`, choose a model, write the job.
   The second menu at the top is the model of that CLI, from its own list (or write any name it knows). On "Automatic",
   choose each CLI's model in Settings > Models.
3. **Ctrl+Shift+F9** or **Stop** ends the job and everything it started.
4. The language (Türkçe / English) and the light or dark look are at the top of Settings.

While something long runs (an install, a build), the step shows how long it has been going on and the last line the program or its
log has written. If the model itself is slow, the line at the bottom says that it is thinking or writing, and for how long.

Closing the window leaves Kovan next to the clock. Right-click the icon and choose Quit to close it,
or turn this off in Settings.

## Web pages

Kovan works with a page's own structure (its links, buttons and fields), not with a picture of it.
It does so in a browser window of its own, with Chrome, Edge or Brave. Sign in to a site there once and
it stays signed in. Your everyday browser is not touched.

- Passwords, cards and one-time codes: the model says which fields to fill, Kovan asks you and writes the values into
  the page itself. The model never sees them, they are not logged, and card and code fields show as dots in screenshots.
- A saved account is used only on the exact site it was saved for, never on an unencrypted page. You can choose not to be
  asked again for a site. A card is asked for every time and its security code (CVC) is not saved.
- What you save is in the Windows Credential Manager. Another program running under your Windows account could read it there.
  Manage it in Settings > Passwords.
- A robot check (CAPTCHA) is yours to pass: Kovan stops, shows you the page, and goes on by itself once you are through.
  It never solves one. A timed recipe waits 10 minutes, then gives that step up.
- Sending a message, uploading a file and buttons such as Buy, Delete or Send are asked first.
- While that window is open, other programs on this computer could also control it. Close it if that worries you.


### In your own browser instead

Settings > General > Web pages > **My browser** makes Kovan open a new window in the browser you use every day, where you
are signed in. Why this is not the default: Chrome does not let another program drive the profile you use every day through
the page's structure, so Kovan reads that window from the outside, as it reads any program. That is slower, long pages are read in
parts, and the model sees what your accounts show in that window. You enter passwords and pass robot checks yourself.

## Forms from documents

Say "fill in this form with the invoice in Downloads". Kovan reads the document (PDF, Word, Excel, text, or a photo or scan),
looks at the form, and shows a card before it writes anything:

- Under each value is the page and line it came from. Kovan looks for the value in the document itself and does not take the
  model's word for it; dates and amounts are recognised in other spellings too (2026-12-28 is 28.12.2026).
- **Red** means the value is not in the document: the model worked it out, or made it up. **Empty** means the document does not
  say it. Both come first in the list. Correct or complete them there.
- "Fill in" writes the values. The form is never sent; that is a step of its own.
- On Full auto the card is skipped only if every value was found in the document's own text.

It works on web pages and in programs that show their fields to Windows, which most do. In a program that shows only a
picture, Kovan clicks the places on the screenshot, which is less sure. Scans are read by Windows' own text recognition, on your
computer, in the languages Windows has installed; look closely at the digits. Programs run as administrator are out of reach.

## Many files at once

When a job moves, copies, renames or deletes more than a few files, Kovan works out every single one and shows the list first.

- Untick what should stay as it is, one by one or a whole group. Deletions stand first, in red.
- Nothing is overwritten: a name that is taken gets a number, shown in honey.
- Deleted files go to the Recycle Bin. On a drive without one (USB, network) they are not deleted.
- **Undo** stays at the top afterwards, and "undo that" works too. Files are put back where they were; what you changed since is left
  alone. The last 30 jobs can be undone, also after a restart. Deleted files you restore from the Recycle Bin.
- On Full auto the list is not shown, but the job can be undone just the same.
- Files of Windows and of installed programs are refused.

Files changed by a PowerShell command are not in this list and cannot be undone here; the model is told to use the list instead.

## Lookouts

Say "tell me when this render is done", or press **Lookout** in the sidebar and draw the place yourself. Your computer then looks
every two seconds. No model runs and nothing is sent anywhere until it happens.

| When | For |
|---|---|
| It stops | Renders, installers, progress bars: nothing has moved there for a while |
| It changes | Anything new in that place |
| Words | "Complete" appears, or "Working…" goes away |
| Number | A price, temperature or percentage goes above or below a value |
| Download | The browser's running downloads end |
| Program | A program is closed |

Then Kovan tells you, starts a job you wrote, puts the computer to sleep or shuts it down. Before it goes off you have 60 seconds to
cancel, and programs with unsaved work can hold it back.

- The place belongs to its window: you may move the window and in most programs cover it, but not minimize it. The screen stays on meanwhile, and a locked
  screen cannot be watched.
- Words and numbers are read by Windows' text recognition. While setting it up you see what it reads there; draw the place tightly.
- Lookouts end when you quit Kovan. Closing its window is fine.

## A second opinion

Choose a model under Settings > Models > Second opinion. On every step that is risky (the ones *Balanced* asks about) it reads
the step, what was done before it and what you asked, and says whether it agrees.

- On **Balanced** its opinion appears on the approval card. You need not wait for it.
- On **Full auto** Kovan goes on if it agrees and leaves a short note under the step. If it objects, or gives no answer in
  90 seconds, you are asked. Destructive commands are asked in any case.
- It has no tools and cannot do or allow anything. It uses quota only on risky steps, and those steps are sent to its provider.
- A model from another maker is the better choice: the same model tends to make the same mistake.
- Steps of other agents (MCP) are not looked at.

## Store apps and Outlook

Ask for an app by the name it has in the Start menu ("open Sticky Notes"). Store apps, the new Outlook and Teams are read like any
other window: their buttons, fields and texts have names. A minimized Store app sleeps, so Kovan restores it first.
Sending is asked first, with the Send button and with its shortcuts (Ctrl+Enter, Alt+S) alike.

## Working behind you

With **Behind** on (beside the text box, or in Settings), Kovan leaves your mouse, keyboard and front window alone while you
work: buttons and fields are used through the program itself, and covered windows are read from behind. Where a program allows
no other way, Kovan waits until you pause for two seconds, borrows the mouse for a moment and gives it back. Recipes that
start by themselves always work this way.

While Kovan uses a program that fills the screen, it moves to the right edge and the program becomes narrower beside it, as if
the taskbar were there: you can go on reading, and nothing is covered. The button at its top puts it back. It can be turned off in
Settings, and does not happen with **Behind** on.

A faint light on the edges of the screen shows what Kovan is doing: honey while it works, stronger while it waits for you,
red while it watches you. It can be turned off in Settings.

## Recipes

Save a finished job with "Save as a recipe", write one yourself, or just say "do this every morning at 9".
Writing or saying a recipe's name runs it. The steps that worked are kept as a guide, so the next run is
quicker, and the model adapts where the screen has changed.

**Show it how:** choose it in the sidebar (or say "watch me"), do the job once yourself and press Done. Kovan keeps the names
of the buttons you press and the fields you write in, and makes a recipe of them. What you say meanwhile is kept as a hint.
Password fields and card numbers are not kept. Look the steps over before you save; you can take any of them out.

**When something happens:** a recipe can start when a file arrives in a folder, when a public web page changes, or when a
program opens. Looking costs nothing; the model runs only when something happens. Pages that need a sign-in are not seen.
A recipe that starts more than six times in ten minutes is turned off, in case it is starting itself.

- Timed recipes run while Kovan is open or next to the clock. A time missed by more than 10 minutes is offered, not run.
- Approvals are still asked. In a recipe you can choose not to be asked again for the exact steps you approved.
  A timed run waits 10 minutes for an answer, then refuses that step.

## Voice

Press the microphone, write `/voice`, press **Ctrl+Shift+Space** anywhere, or turn on "Hey Kovan" in Settings.
Turkish and English are told apart by themselves. What you say is sent once you have been quiet for 1.5 seconds (change it
with "Wait when you pause" in Settings; after words that break off it waits 4 seconds), and the
answer is read while it is being written.

- **"Stop" / "Dur"** ends the job. What you say while it works waits its turn. If you go on right after it was sent
  (within 3 seconds, or before it has done anything), it starts again with the whole of what you said. And if the model
  sees that you broke off, it says nothing and waits for the rest.
- **"Yes" / "No"** answers an approval. Destructive commands are approved with the button only.
- **"Stop listening" / "Sesi kapat"** ends the conversation. F9 mutes the microphone while Kovan is in front.
- With "Hey Kovan" on, the microphone stays open but only those two words are looked for. The conversation
  ends after 20 quiet seconds. Windows may not put the computer to sleep by itself while it is on.
- If the chosen microphone is silent and your voice comes from another one, Kovan switches to it and says so.
- **Speaker** in Settings fixes where Kovan is heard; otherwise it follows the default output of Windows.
- If you do not hear Kovan with a Bluetooth headset, choose another microphone than the one named "Hands-Free": that one puts the
  headset in call mode. Kovan does not switch to it by itself.

The first time, Kovan asks to download the voice models (about 690 MB, 1.2 GB on disk) and starts by itself when they are
in. They come from the releases of sherpa-onnx and are checked before use; an interrupted download goes on from where it was.
They are kept in `voice-models` beside `kovan.exe`. (`kovan-cli voice-models` does the same from a terminal.)

With an NVIDIA card, the card writes down what you say, several times faster than the processor. Kovan asks before it
downloads the model for that (574 MB more, from whisper.cpp's page on Hugging Face). "Written down by" in Settings > Voice
chooses: *Automatic*, *Graphics card* (others with Vulkan may work too) or *Processor*. If the card cannot be used, the
processor writes and Settings says why. Speaking always runs on the processor.

All of it happens inside your computer: sound is sent nowhere and not recorded. It takes about 2 GB of memory while
talking, 70 MB while waiting for its name. If something goes wrong, look at `voice-log.txt`: it says what happened,
not what you said.

## Updates

When it opens, Kovan asks GitHub whether there is a newer release and offers it with a button; nothing is installed until
you press it, and the file's SHA-256 is checked. Nothing about you is sent. In Settings you can name another repository,
or write `off` to stop looking. A newer `Kovan-x.y.z.zip` placed in this folder is found too.
Settings, recipes and chats are kept in `%APPDATA%\Kovan`.

## Testing it on your computer

Double-click `Test.cmd`. Kovan opens a test window of its own and checks windows, mouse, keyboard, PowerShell,
permissions, the browser and the voice, and writes `test-report.txt`. It contacts no model and costs nothing.

## Giving Kovan to other agents (MCP)

Turn on Settings > Other agents. The buttons there copy the command; by hand:

    claude mcp add --scope user kovan -- "C:\path\kovan-cli.exe" mcp
    codex mcp add kovan -- "C:\path\kovan-cli.exe" mcp
    copilot mcp add kovan -- "C:\path\kovan-cli.exe" mcp

In KOLONİ paste it under Tools > Servers > Add > "A server, from its page", then have it read the tools.

- If Kovan is closed, the first tool call opens it. Approvals, steps and Stop are in Kovan's window.
- While Kovan works on its own job, calls from others are turned down.
- KOLONİ's MCP client does not pass pictures to the model: there, windows are read as text.
- Codex waits only briefly for a tool; if approvals take longer, add `tool_timeout_sec = 600` under
  `[mcp_servers.kovan]` in its `config.toml`.

## Permissions

| Mode | What is asked |
|---|---|
| Ask every step | Everything but looking |
| Balanced (default) | Commands, writing files, reading the clipboard, ending programs, files that may hold passwords, forms filled from a document, command windows, buttons such as Delete / Send / Pay |
| Full auto | Only destructive commands such as wiping a disk, saving a recipe, and what a second model objects to. Kovan returns to Balanced each time it opens |

- The model cannot click or type in Kovan's own window, so it cannot approve itself.
- The CLIs' own tools are switched off; every step goes through Kovan and is logged in
  `%LOCALAPPDATA%\Kovan\logs`. Of typed text only the length is kept.
- The API key is kept in the Windows Credential Manager.

## If Kovan does not open

Look at `crash-log.txt` beside `kovan.exe`: it says why.

## Known limits

- "Balanced" is a filter, not a guarantee: a button whose name cannot be read may be clicked without asking,
  and a destructive command written in an unusual way, or typed in pieces, may be missed.
- Text on the screen or on a page may try to trick the model. Do not use Full auto with pages you do not trust.
- UAC prompts, the lock screen and programs opened as administrator cannot be used.
- Screenshots and the text that is read go to the provider of the chosen model (not with a local model).
- agy may not see screenshots; it reads windows as text. It also starts anew for every message, the other CLIs stay open.
- Copilot finds your GitHub sign-in through `gh` (`gh auth login`).

## Command line

    kovan-cli run --engine claude "Move the PDFs in Downloads to Documents\PDF"
    kovan-cli run --recipe "Download the report"

Nobody is there to ask, so risky steps are refused; `--full-auto` allows them.
With `--second codex` as well (or `--second api=model-name`), a step the second model does not agree with is refused.

## Building

On Windows, with [Rust](https://rustup.rs) (the MSVC toolchain):

    cargo build --release
    cd voice
    cargo build --release

The first makes `kovan.exe` and `kovan-cli.exe`, the second `kovan-voice.exe` (it downloads the sherpa-onnx library
itself). For listening on the graphics card, `voice/card/CMakeLists.txt`
says how `kovan-card.dll` is built (it needs the Vulkan SDK). Put the three programs, sherpa-onnx's two `.dll` files and that one in one folder, and `voice/kws` in it as `voice-models\kws`. Tests: `cargo test` in both folders.

| Where | What |
|---|---|
| `src/policy.rs` | Permission decisions |
| `src/session.rs`, `src/tools.rs` | Running the tools, and their list |
| `src/document.rs`, `src/session/form.rs` | Reading documents, and filling forms from them |
| `src/files.rs`, `src/session/plan.rs` | Work on many files, and undoing it |
| `src/lookout.rs` | Lookouts |
| `src/second.rs` | The second opinion |
| `src/engines.rs`, `src/models.rs` | Drivers for the CLIs, and their lists of models |
| `src/desktop/` | Screen, mouse, keyboard, windows, tray, edge light |
| `src/web.rs`, `src/web.js` | The browser |
| `src/recipes.rs`, `src/triggers.rs` | Recipes, their times and events |
| `src/secrets.rs` | Accounts and cards |
| `src/voice.rs`, `src/voice_models.rs`, `voice/` | Voice |
| `src/mcp.rs`, `src/bridge.rs` | Kovan as an MCP server |
| `src/update.rs` | Updating itself |
| `src/bin/` | The window and the command line |
| `tests/` | Kovan from the outside, with a scripted model. Each file in `src/` also tests itself, at its end |
| `scripts/`, `.github/workflows/` | Packaging and releases |
| `pages/` | The website, [as described there](../pages/README.md) |
| `assets/blender/` | The icon and the banner, as Blender scripts (`pip install bpy`) |

### Releases

GitHub does the packaging (`.github/workflows`):

- **Check** runs on every pull request: the version, format (`cargo fmt`), lints (`cargo clippy`), complexity
  ([lizard](https://github.com/terryyin/lizard)), the tests, the whole Windows package, and that package on a real
  Windows. The package can be downloaded from the run and tried. `bash scripts/package.sh` makes the same one on Linux.
- **Release** runs on every push to `main`. If the version in `Cargo.toml` has no release yet, it checks and builds the
  package and publishes it, with what changed since the last release. If it has one, nothing is released.
- So a new release is a new version, merged: `python scripts/version.py 0.2.0` writes it everywhere it stands. The
  **Version** check in the pull request says whether merging will release it.

Pictures in the README come from Kovan with a scripted test model.

## Thanks

The way the CLIs are run was adapted from [KOLONİ](https://github.com/flyingriverhorse/Koloni).
Listening is Whisper large-v3-turbo (MIT), speaking is Supertonic 3 (OpenRAIL-M), the wake word a sherpa-onnx
zipformer (Apache-2.0), the engine sherpa-onnx (Apache-2.0) with ONNX Runtime (MIT), echo removal Sonora (BSD-3),
listening on the graphics card whisper.cpp (MIT).
