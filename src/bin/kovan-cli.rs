//! Kovan's console program: giving a job from the command line, and two helpers the CLIs use.

use kovan::engines::{self, Failure, Turn};
use kovan::policy::Mode;
use kovan::proc::Stop;
use kovan::second::Second;
use kovan::session::{Answer, Event, Rules, Sink};
use kovan::voice_models::Stage;
use kovan::{bridge, desktop, store};
use std::io::Write;
use std::sync::Arc;

const HELP: &str = "Kovan, from the command line

  kovan-cli run [options] \"what to do\"

    --engine NAME   auto, claude, codex, copilot, agy or api
    --model NAME    that engine's model
    --recipe NAME   run a saved recipe instead of a text
    --second NAME   another engine that looks at risky steps too: with --full-auto, a step
                    it does not agree with is refused; add =MODEL for its model
    --full-auto     allow risky steps too (destructive commands are still refused)

  kovan-cli models  lists the models each installed engine offers
  kovan-cli voice-models   downloads the voice models if they are missing
  kovan-cli mcp     gives Kovan to other agents as an MCP server (Settings > Other agents)
  kovan-cli test    tests Kovan on this computer and writes a report

  Nobody is here to ask, so every step that needs approval is refused.
  Ctrl+Shift+F9 stops the job.";

fn voice_models() -> i32 {
    kovan::lang::choose("en");
    let last = std::cell::Cell::new(-1);
    let done = kovan::voice_models::fetch(&store::load().voice.ears, &Stop::default(), &|now| {
        let (percent, what) = match now {
            Stage::Loading(done, all) => ((done * 100 / all.max(1)) as i32, "downloaded"),
            Stage::Unpacking(part) => ((part * 100.0) as i32, "unpacked"),
        };
        if last.replace(percent) != percent {
            print!("\r{percent} % {what}    ");
            let _ = std::io::stdout().flush();
        }
    });
    match done {
        Ok(folder) => {
            println!("\nThe voice models are in {}", folder.display());
            0
        }
        Err(why) => {
            println!("\n{why}");
            1
        }
    }
}

fn models() -> i32 {
    kovan::lang::choose("en");
    let settings = store::load();
    for (id, name) in engines::ENGINES.iter().filter(|(id, _)| engines::available(&settings, id)) {
        println!("{}", if *id == "api" { engines::label(id) } else { name });
        match kovan::models::list(&settings, id) {
            Ok(list) if list.is_empty() => println!("  (it gives no list)"),
            Ok(list) => list.iter().for_each(|m| println!("  {:<24} {}", m.id, m.about)),
            Err(why) => println!("  {why}"),
        }
    }
    0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("mcp-bridge") => args.get(1).map_or(1, |file| bridge::carry(file)),
        Some("mcp") => bridge::guest(),
        Some("models") => models(),
        Some("voice-models") => voice_models(),
        Some("agy-hook") => bridge::agy_hook(),
        Some("test") => kovan::trial::run(),
        Some("test-window") => kovan::trial::form(),
        Some("run") => run(&args[1..]),
        _ => {
            println!("{HELP}");
            0
        }
    };
    std::process::exit(code);
}

/// The job and the model from the command line; the rest goes into the settings.
fn read_options(args: &[String], settings: &mut store::Settings) -> Result<(String, Option<String>), String> {
    let mut task = String::new();
    let mut model = None;
    let mut rest = args.iter();
    while let Some(one) = rest.next() {
        match one.as_str() {
            "--engine" => settings.engine = rest.next().cloned().unwrap_or_default(),
            "--model" => model = rest.next().cloned(),
            "--second" => {
                let name = rest.next().cloned().unwrap_or_default();
                let (engine, model) = name.split_once('=').unwrap_or((&name, ""));
                settings.second = engine.into();
                settings.models.insert("second".into(), model.into());
            }
            "--full-auto" => settings.mode = Mode::FullAuto,
            "--recipe" => {
                let name = rest.next().cloned().unwrap_or_default();
                match kovan::recipes::find(&kovan::recipes::load(), &name) {
                    Some(recipe) => task = kovan::recipes::prompt(recipe),
                    None => {
                        return Err(format!("there is no recipe {name}"));
                    }
                }
            }
            other if other.starts_with("--") => {
                return Err(format!("unknown option: {other}\n\n{HELP}"));
            }
            other => task = [task.as_str(), other].join(" ").trim().to_string(),
        }
    }
    Ok((task, model))
}

fn run(args: &[String]) -> i32 {
    desktop::prepare_process();
    let mut settings = store::load();
    kovan::lang::choose("en");
    settings.second.clear(); // (only where asked for: it uses quota)
    settings.mode = Mode::Balanced;
    settings.background = false;
    settings.visible = false; // (nobody may be watching: take the shortest way)
    let (task, model) = match read_options(args, &mut settings) {
        Ok(read) => read,
        Err(why) => {
            eprintln!("{why}");
            return 2;
        }
    };
    if task.is_empty() || (settings.engine != "auto" && !engines::ENGINES.iter().any(|(id, _)| *id == settings.engine)) {
        eprintln!("{HELP}");
        return 2;
    }
    if !settings.second.is_empty() && !engines::ENGINES.iter().any(|(id, _)| *id == settings.second) {
        eprintln!("--second takes one of claude, codex, copilot, agy and api");
        return 2;
    }
    if let Some(model) = model {
        settings.models.insert(settings.engine.clone(), model);
    }
    let stop = Stop::default();
    let on_key = stop.clone();
    if let Err(why) = desktop::stop_key(move || on_key.set()) {
        eprintln!("no stop shortcut: {why}");
    }
    let rules = Rules::default();
    *rules.mode.lock().unwrap() = settings.mode;
    *rules.second.lock().unwrap() = Second::new(&settings);
    let sink: Sink = Arc::new(|event| match event {
        Event::Engine { name } => eprintln!("[{name}]"),
        Event::Model(model) => eprintln!("[model: {model}]"),
        Event::Text(text) => {
            print!("{text}");
            let _ = std::io::stdout().flush();
        }
        Event::Tool { line, .. } => eprintln!("\n· {}", kovan::session::clip(&line, 300)),
        Event::ToolDone { ok, result, .. } if !ok => eprintln!("  failed: {}", kovan::session::clip(&result, 300)),
        Event::Looking(Some(name)) => eprintln!("  {name} is looking at this step"),
        Event::Agreed { name, why } => eprintln!("  {name} agrees: {why}"),
        Event::Ask { why, second, reply, .. } => {
            eprintln!("  needed approval, refused: {why}");
            if let Some(look) = second.map(|s| s.lock().unwrap().clone()) {
                if let Some(said) = look.said {
                    eprintln!("  {}: {}", look.name, said.why);
                }
            }
            let _ = reply.send(Answer::No);
        }
        Event::Notice(text) => eprintln!("[{text}]"),
        // (The question stays unanswered: when its sender is dropped the tool says "nobody is there".)
        _ => {}
    });
    kovan::web::USERS.store(settings.own_browser, std::sync::atomic::Ordering::Relaxed);
    let talk = [Turn { user: true, text: task }];
    match engines::run_task(&settings, &talk, rules, stop, sink, &Default::default()) {
        Ok(_) => {
            println!();
            0
        }
        Err(Failure::Stopped) => {
            eprintln!("\nstopped");
            130
        }
        Err(Failure::Failed(why)) => {
            eprintln!("\n{why}");
            1
        }
    }
}
