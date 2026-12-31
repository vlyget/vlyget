//! `vlyget` in the terminal.

mod args;
mod jobs;
mod show;

use args::Args;
use jobs::{Job, Source};
use serde::{Deserialize, Serialize};
use serde_json::json;
use show::Screen;
use std::path::Path;
use std::process::ExitCode;
use vlyget_core::app::{Actual, Status};
use vlyget_core::catalog::{Advice, Listed};
use vlyget_core::doctor::Finding;
use vlyget_core::github::Repo;
use vlyget_core::install::{Installed, Options};
use vlyget_core::places::OWN_ID;
use vlyget_core::{Error, Kind, Places, Result, Version, VlyGet};

fn main() -> ExitCode {
    let args = match Args::read() {
        Ok(args) => args,
        Err(error) => {
            // Even then, whoever asked for JSON gets it.
            let is_json = std::env::args().any(|arg| arg == "--json");
            return Screen::new(is_json, false).finish(Err(error));
        }
    };
    let mut screen = Screen::new(args.json, args.quiet);
    let result = run(&args, &mut screen);
    let code = screen.finish(result);
    // From Windows' settings, for example. Otherwise nobody could read it.
    if !args.yes && !args.json && screen.can_ask() && vlyget_core::windows::system::owns_console() {
        screen.wait_for_enter();
    }
    code
}

fn run(args: &Args, screen: &mut Screen) -> Result<()> {
    if args.command == "help" {
        screen.say(args::HELP.trim_end());
        return Ok(());
    }
    if args.command == "version" {
        let version = env!("CARGO_PKG_VERSION");
        let for_tests = if vlyget_core::places::IS_FOR_TESTS { " (for tests)" } else { "" };
        screen.say(format!("vlyget {version}{for_tests}"));
        screen.set("version", version.into());
        return Ok(());
    }
    let vlyget = VlyGet::new(Places::find()?);
    if ["install", "update", "self-update", "import", "uninstall", "rollback"].contains(&args.command.as_str())
        && !args.dry_run
    {
        vlyget.recover(screen)?;
    }
    let first = || args.values.first().map(String::as_str).unwrap_or_default();
    match args.command.as_str() {
        "install" => {
            // The same one twice would only fail the second time.
            let mut jobs: Vec<Job> = Vec::new();
            for text in &args.values {
                let job = Job::read(text);
                if !jobs.iter().any(|other| other.source == job.source) {
                    jobs.push(job);
                }
            }
            jobs::run(&vlyget, args, jobs, screen).map(|_| ())
        }
        "update" => update(&vlyget, args, args.values.first().map(String::as_str), screen),
        "self-update" => self_update(&vlyget, args, screen),
        "doctor" => doctor(&vlyget, args.fix, screen),
        "search" => search(&vlyget, &args.values.join(" "), screen),
        "refresh" => refresh(&vlyget, screen),
        "pin" => pin(&vlyget, first(), true, screen),
        "unpin" => pin(&vlyget, first(), false, screen),
        "export" => export(&vlyget, args, first(), screen),
        "import" => import(&vlyget, args, first(), screen),
        "uninstall" => uninstall(&vlyget, args, first(), screen),
        "rollback" => rollback(&vlyget, args, first(), screen),
        "list" => list(&vlyget, screen),
        "info" => info(&vlyget, first(), screen),
        "inspect" => inspect(&vlyget, first(), screen),
        "unpack" => unpack(&vlyget, first(), &args.values[1], screen),
        _ => unreachable!("reading the arguments checked it"),
    }
}

/// Shows what's newer, or installs it.
fn update(vlyget: &VlyGet, args: &Args, only: Option<&str>, screen: &mut Screen) -> Result<()> {
    let mut installed = match only {
        Some(id) => vec![vlyget.status(id)?],
        None => vlyget.list()?,
    };
    vlyget.catalog_if_possible(screen)?;
    let mut unchecked = Vec::new();
    for status in &mut installed {
        let (id, name) = (&status.id, &status.app.active.header.name);
        let Some(repo) = vlyget.source(id, status.app.active.source.as_ref()) else {
            let what = format!("{name} was installed from a file, so VlyGet doesn't know where its updates are.");
            let next = "Install it once by the address of its repository. From then on it's updated from there.";
            if only.is_some() {
                return Err(Error::new(Kind::NotFound, what, next));
            }
            screen.say(format!("{what} {next}"));
            continue;
        };
        match vlyget.releases(&repo, screen) {
            Ok(_) => {}
            Err(error) if only.is_some() || error.kind == Kind::Cancelled => return Err(error),
            // The others can still be updated.
            Err(error) => {
                screen.warn(&format!("{name} couldn't be checked for updates. {}", error.what));
                unchecked.push(id.clone());
                continue;
            }
        }
        let version = status.version().unwrap_or(status.app.active.version);
        status.advice = vlyget.advice(id, status.app.active.source.as_ref(), version);
    }
    // The newest VlyGet is only needed for the next time.
    installed.sort_by_key(|status| status.id == OWN_ID);
    let mut jobs = Vec::new();
    let mut found = Vec::new();
    for status in installed.iter().filter(|status| !unchecked.contains(&status.id)) {
        let (id, name) = (&status.id, &status.app.active.header.name);
        let version = version_text(status);
        let to = match &status.advice {
            Advice::Newer(newer) => *newer,
            Advice::Blocked { instead, .. } => {
                screen.warn(&blocked_text(status).unwrap_or_default());
                match instead {
                    // Going back needs someone who asked for this app.
                    Some(instead) if status.version() < Some(*instead) || only.is_some() => *instead,
                    _ => continue,
                }
            }
            _ => continue,
        };
        if status.version().is_none() {
            screen.warn(&format!("The version of {name} isn't known. To get {to}: vlyget install {id} --repair"));
            continue;
        }
        found.push(json!({ "id": id, "from": version, "to": to.to_string(), "pinned": status.app.pinned }));
        if status.app.pinned {
            screen.say(format!(
                "{name} {version} is pinned, so it isn't updated to {to}. To change that: vlyget unpin {id}"
            ));
        } else {
            if only.is_none() && !args.all {
                screen.say(format!("{name} {version} can be updated to {to}"));
            }
            jobs.push(Job { is_known: true, ..Job::named(id, Some(to)) });
        }
    }
    if found.is_empty() && unchecked.is_empty() {
        screen.say(if only.is_some() { "It's up to date." } else { "Everything is up to date." });
    }
    screen.set("updates", found.into());
    screen.set("unchecked", unchecked.into());
    if only.is_none() && !args.all {
        if !jobs.is_empty() {
            screen.say("\nTo update them, run: vlyget update --all");
        }
        return Ok(());
    }
    jobs::run(vlyget, args, jobs, screen).map(|_| ())
}

fn self_update(vlyget: &VlyGet, args: &Args, screen: &mut Screen) -> Result<()> {
    if vlyget.status(OWN_ID).is_err() {
        let what = "This VlyGet wasn't installed with its installer, so it can't update itself.";
        return Err(Error::new(Kind::NotFound, what, "The README of VlyGet has the command that installs it."));
    }
    update(vlyget, args, Some(OWN_ID), screen)
}

fn doctor(vlyget: &VlyGet, can_fix: bool, screen: &mut Screen) -> Result<()> {
    let (fixed, found) = if can_fix { vlyget.fix(screen)? } else { (Vec::new(), vlyget.examine()) };
    let to_json = |finding: &Finding| {
        json!({
            "about": finding.about, "what": finding.what, "advice": finding.advice, "canFix": finding.can_fix,
            "isProblem": finding.is_problem,
        })
    };
    screen.set("fixed", fixed.iter().map(to_json).collect::<Vec<_>>().into());
    screen.set("findings", found.iter().map(to_json).collect::<Vec<_>>().into());
    fixed.iter().for_each(|finding| screen.say(format!("Repaired: {}", finding.what)));
    for finding in &found {
        let kind = if finding.is_problem { "Problem" } else { "Note" };
        screen.say(format!("{kind}: {}\n  {}", finding.what, finding.advice));
    }
    let problems = found.iter().filter(|finding| finding.is_problem).count();
    if problems == 0 {
        screen.say("Everything is fine.");
        return Ok(());
    }
    let what = if problems == 1 { "There's 1 problem.".into() } else { format!("There are {problems} problems.") };
    let error = Error::new(Kind::Problems, what, "What to do about it is with each one.");
    Err(if fixed.is_empty() { error } else { error.with_changed(format!("{} were repaired.", fixed.len())) })
}

/// None if it isn't blocked.
fn blocked_text(status: &Status) -> Option<String> {
    let Advice::Blocked { reason, instead, is_whole_app } = &status.advice else { return None };
    let (id, name) = (&status.id, &status.app.active.header.name);
    if *is_whole_app {
        return Some(format!("{name} is blocked: {reason}. You should remove it: vlyget uninstall {id}"));
    }
    let start = format!("{name} {} is blocked: {reason}.", version_text(status));
    Some(match instead {
        Some(instead) if status.version() > Some(*instead) => format!(
            "{start} The newest good version is {instead}, which is older. To go back: vlyget install {id} --allow-older"
        ),
        Some(instead) => format!("{start} To get {instead}, which is good: vlyget install {id}"),
        None => format!("{start} To look for a good version: vlyget update {id}"),
    })
}

fn search(vlyget: &VlyGet, text: &str, screen: &mut Screen) -> Result<()> {
    let catalog = vlyget.recent_catalog(screen)?;
    let found = catalog.search(text);
    let installed = vlyget.list()?;
    if found.is_empty() {
        screen.say(format!("The catalog has nothing for {text:?}."));
    }
    let width = found.iter().map(|app| app.id.len()).max().unwrap_or(0);
    let mut list = Vec::new();
    for app in found {
        let have = installed.iter().find(|status| status.id == app.id).map(version_text);
        let note = have.as_ref().map_or(String::new(), |have| format!(" (you have {have})"));
        screen.say(format!("{:width$}  {}{note}", app.id, app.description));
        list.push(json!({
            "id": app.id, "name": app.name, "description": app.description, "repo": app.repo, "installed": have,
        }));
    }
    screen.set("apps", list.into());
    Ok(())
}

fn refresh(vlyget: &VlyGet, screen: &mut Screen) -> Result<()> {
    let count = vlyget.refresh(screen)?.apps.len();
    screen.say(format!("The catalog has {count} apps. To look for updates: vlyget update"));
    screen.set("apps", count.into());
    Ok(())
}

fn pin(vlyget: &VlyGet, id: &str, is_pinned: bool, screen: &mut Screen) -> Result<()> {
    let is_new = vlyget.set_pinned(id, is_pinned, screen)?;
    let status = vlyget.status(id)?;
    let name = &status.app.active.header.name;
    screen.say(match (is_pinned, is_new) {
        (true, true) => format!("{name} is pinned to {}. \"vlyget update\" leaves it alone.", version_text(&status)),
        (true, false) => format!("{name} was already pinned."),
        (false, true) => format!("{name} isn't pinned any more."),
        (false, false) => format!("{name} wasn't pinned."),
    });
    if is_pinned && status.app.active.header.updates_itself() {
        screen.warn(&format!("{name} can update itself, and a pin doesn't stop that."));
    }
    screen.set("app", to_json(&status));
    Ok(())
}

/// Which apps to install on another PC.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AppList {
    /// The version of this format.
    vlyget_list: u32,
    apps: Vec<AppListItem>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AppListItem {
    id: String,
    /// Only matters if it's pinned. Otherwise the newest one is installed.
    version: Version,
    pinned: bool,
    /// Where it's from. Without it, the catalog has to have the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repo: Option<Repo>,
}

fn export(vlyget: &VlyGet, args: &Args, path: &str, screen: &mut Screen) -> Result<()> {
    if Path::new(path).exists() && !args.yes {
        let next = "Choose another name, or use --yes to replace it.";
        return Err(Error::new(Kind::Conflict, format!("{path} already exists."), next));
    }
    let item = |status: Status| AppListItem {
        version: status.version().unwrap_or(status.app.active.version),
        id: status.id,
        pinned: status.app.pinned,
        repo: status.app.active.source,
    };
    let list = AppList { vlyget_list: 1, apps: vlyget.list()?.into_iter().map(item).collect() };
    let json = serde_json::to_vec_pretty(&list).expect("it's only text and numbers");
    vlyget_core::record::write_file(Path::new(path), &json)
        .map_err(|error| Error::failed(format!("Could not write {path}: {error}"), "Choose another place."))?;
    screen.say(format!("Saved {} apps to {path}. On another PC: vlyget import {path}", list.apps.len()));
    screen.set("file", path.into());
    screen.set("apps", list.apps.len().into());
    Ok(())
}

fn import(vlyget: &VlyGet, args: &Args, path: &str, screen: &mut Screen) -> Result<()> {
    let bad = |problem: String| {
        Error::new(Kind::Usage, format!("{path} isn't a list from \"vlyget export\": {problem}."), "Check the file.")
    };
    let json = std::fs::read(path)
        .map_err(|error| Error::new(Kind::NotFound, format!("Could not read {path}: {error}"), "Check the path."))?;
    let list: AppList = serde_json::from_slice(&json).map_err(|error| bad(error.to_string()))?;
    if list.vlyget_list != 1 {
        return Err(bad(format!("it has version {}, which needs a newer VlyGet", list.vlyget_list)));
    }
    list.apps.iter().try_for_each(|item| vlyget_core::names::check_id(&item.id)).map_err(bad)?;

    let installed: Vec<String> = vlyget.list()?.into_iter().map(|status| status.id).collect();
    let (skipped, wanted): (Vec<_>, Vec<_>) = list.apps.into_iter().partition(|item| installed.contains(&item.id));
    let skipped: Vec<String> = skipped.into_iter().map(|item| item.id).collect();
    if !skipped.is_empty() {
        screen.say(format!("Already installed, so left as they are: {}", skipped.join(", ")));
    }
    screen.set("skipped", skipped.into());
    if wanted.is_empty() {
        screen.say("There's nothing to install.");
        screen.set("results", json!([]));
        return Ok(());
    }
    let job = |item: &AppListItem| {
        let version = item.pinned.then_some(item.version);
        let source = match &item.repo {
            Some(repo) => Source::Address(repo.clone(), version),
            None => Source::Name(item.id.clone(), version),
        };
        Job { or_newest: true, ..Job::new(&item.id, source) }
    };
    let jobs = wanted.iter().map(job).collect();
    let done = jobs::run(vlyget, args, jobs, screen)?;
    if !args.dry_run {
        for item in wanted.iter().filter(|item| item.pinned) {
            if done.iter().any(|done| done.is_ok && done.label == item.id) {
                vlyget.set_pinned(&item.id, true, screen)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn stopped() -> Error {
    Error::new(Kind::Cancelled, "Stopped, as you asked.", "")
}

fn tell(installed: &Installed, name: &str, what: &str, screen: &mut Screen) {
    screen.set("version", installed.version.to_string().into());
    screen.set("from", installed.from.map(|from| from.to_string()).into());
    screen.set("reopened", installed.reopened.into());
    let reopened = if installed.reopened { ", and running again" } else { "" };
    screen.say(format!("{name} {} {what}{reopened}.", installed.version));
}

fn uninstall(vlyget: &VlyGet, args: &Args, id: &str, screen: &mut Screen) -> Result<()> {
    let status = vlyget.status(id)?;
    let header = &status.app.active.header;
    screen.set("app", json!({ "id": id, "name": header.name }));
    screen.say(format!("Uninstall: {} {}", header.name, version_text(&status)));
    let folders: Vec<String> = header.data_folders.clone();
    if args.purge && !folders.is_empty() {
        screen.say(format!("  This also deletes its settings, in {}", folders.join(" and ")));
    }
    if status.is_running {
        screen.say("  It's running, and will be closed.");
    }
    if args.dry_run {
        screen.set("dryRun", true.into());
        screen.set("isRunning", status.is_running.into());
        screen.set("purge", if args.purge { json!(folders) } else { json!([]) });
        screen.say("\nThis was only a look. Nothing was changed.");
        return Ok(());
    }
    let mut options = Options { force: args.force, keep_apps: args.keep_apps, ..Options::default() };
    let others = if id == OWN_ID { vlyget.others()? } else { Vec::new() };
    let mut question = "\nUninstall?";
    if !others.is_empty() && !args.keep_apps && !args.yes && screen.can_ask() {
        screen.warn(&format!(
            "These apps are still installed: {}. They'd still work, but couldn't be updated or removed until VlyGet \
             is installed again.",
            others.join(", ")
        ));
        question = "\nUninstall VlyGet and keep them?";
        options.keep_apps = true;
    }
    if !args.yes && !screen.ask(question, options.keep_apps == args.keep_apps)? {
        return Err(stopped());
    }
    let removed = vlyget.uninstall(id, args.purge, options, screen)?;
    let list = |folders: &[std::path::PathBuf]| -> Vec<String> {
        folders.iter().map(|folder| folder.display().to_string()).collect()
    };
    let (left, purged) = (list(&removed.left), list(&removed.purged));
    screen.say(format!("{} is uninstalled.", removed.name));
    if !left.is_empty() {
        screen.say(format!("Its own files are still in {}", left.join(" and ")));
    }
    screen.set("left", left.into());
    screen.set("purged", purged.into());
    Ok(())
}

fn rollback(vlyget: &VlyGet, args: &Args, id: &str, screen: &mut Screen) -> Result<()> {
    let status = vlyget.status(id)?;
    let target = vlyget.rollback_target(&status)?.kept;
    let name = &status.app.active.header.name;
    screen.set("app", json!({ "id": id, "name": name }));
    screen.say(format!("Go back: {name} {} to {}", version_text(&status), target.version));
    if status.is_running {
        screen.say("  It's running, and will be closed and opened again.");
    }
    if args.dry_run {
        screen.set("dryRun", true.into());
        screen.set("version", target.version.to_string().into());
        screen.set("isRunning", status.is_running.into());
        screen.say("\nThis was only a look. Nothing was changed.");
        return Ok(());
    }
    if !args.yes && !screen.ask("\nGo back?", true)? {
        return Err(stopped());
    }
    let done = vlyget.rollback(id, Options { force: args.force, ..Options::default() }, screen)?;
    tell(&done, name, "is active again", screen);
    if status.app.active.header.updates_itself() {
        screen.warn(&format!("{name} can update itself, and may do that again. A pin doesn't stop that."));
    }
    if status.app.pinned {
        return Ok(());
    }
    if args.yes || !screen.can_ask() {
        screen.say(format!("To stay on this version, run: vlyget pin {id}"));
    } else if screen.ask("\nPin it, so that \"vlyget update\" leaves it on this version?", true)? {
        return pin(vlyget, id, true, screen);
    }
    Ok(())
}

fn version_text(status: &Status) -> String {
    status.version().map_or("(unknown version)".into(), |version| version.to_string())
}

/// What's unusual about it.
fn notes(status: &Status) -> Vec<String> {
    let mut notes = Vec::new();
    match status.actual {
        Actual::AsRecorded if status.app.active.updated_itself.is_some() => notes.push("updated itself".into()),
        Actual::AsRecorded => {}
        Actual::UpdatedItself(_) => notes.push(format!("updated itself from {}", status.app.active.version)),
        Actual::Changed => notes.push("changed by something else".into()),
        Actual::Missing => notes.push("its files are missing".into()),
    }
    if status.app.pinned {
        notes.push("pinned".into());
    }
    match &status.advice {
        Advice::Newer(newer) => notes.push(format!("{newer} is available")),
        Advice::Blocked { .. } => notes.push("BLOCKED".into()),
        _ => {}
    }
    if status.is_running {
        notes.push("running".into());
    }
    notes
}

fn to_json(status: &Status) -> serde_json::Value {
    let app = &status.app;
    json!({
        "id": status.id,
        "name": app.active.header.name,
        "version": status.version().map(|version| version.to_string()),
        "installedVersion": app.active.version.to_string(),
        "updatedItself": matches!(status.actual, Actual::UpdatedItself(_)) || app.active.updated_itself.is_some(),
        "isDamaged": status.is_damaged(),
        "isRunning": status.is_running,
        "repo": app.active.source,
        "previous": app.previous.as_ref().map(|kept| kept.version.to_string()),
        "installed": app.installed,
        "pinned": app.pinned,
        "newer": match status.advice { Advice::Newer(newer) => Some(newer), _ => None },
        "blocked": match &status.advice { Advice::Blocked { reason, .. } => Some(reason), _ => None },
    })
}

fn list(vlyget: &VlyGet, screen: &mut Screen) -> Result<()> {
    let all = vlyget.list()?;
    if all.is_empty() {
        screen.say("VlyGet hasn't installed any apps.");
    }
    let width =
        |text: &dyn Fn(&Status) -> String| all.iter().map(|status| text(status).chars().count()).max().unwrap_or(0);
    let (ids, versions) = (width(&|status| status.id.clone()), width(&version_text));
    for status in &all {
        let line = format!("{:ids$}  {:versions$}  {}", status.id, version_text(status), notes(status).join(", "));
        screen.say(line.trim_end());
    }
    warn_about_blocked(&all, screen);
    screen.set("apps", all.iter().map(to_json).collect::<Vec<_>>().into());
    Ok(())
}

fn warn_about_blocked(all: &[Status], screen: &mut Screen) {
    all.iter().filter_map(blocked_text).for_each(|text| screen.warn(&text));
}

/// About an app that isn't installed.
fn info_from_catalog(vlyget: &VlyGet, app: &Listed, screen: &mut Screen) -> Result<()> {
    screen.say(format!("{} (not installed)", app.name));
    screen.say(format!("  {}", app.description));
    screen.say(format!("  From       {}", app.repo));
    screen.set("listed", json!(app));
    if let Some(reason) = &app.blocked {
        screen.warn(&format!("{} is blocked, so it can't be installed: {reason}", app.name));
        return Ok(());
    }
    let releases = match vlyget.releases(&app.repo, screen) {
        Ok(releases) => releases,
        Err(error) if error.kind == Kind::Cancelled => return Err(error),
        Err(error) => {
            screen.warn(&format!("Its versions aren't known. {}", error.what));
            return Ok(());
        }
    };
    screen.say(if releases.is_empty() { "  It has no release for VlyGet yet." } else { "  Versions:" });
    for release in &releases {
        let note = app.blocks(release.version).map_or(String::new(), |reason| format!("  BLOCKED: {reason}"));
        let size = show::size(release.size);
        screen.say(format!("  - {:<9} {}  {size:>8}{note}", release.version.to_string(), release.released));
    }
    if !releases.is_empty() {
        screen.say(format!("\nTo install it: vlyget install {}", app.id));
    }
    screen.set("releases", json!(releases));
    Ok(())
}

fn info(vlyget: &VlyGet, id: &str, screen: &mut Screen) -> Result<()> {
    let status = match vlyget.status(id) {
        Err(error) if error.kind == Kind::NotFound => {
            let catalog = vlyget.recent_catalog(screen)?;
            let app = catalog.app(id).ok_or_else(|| jobs::not_in_catalog(id))?;
            return info_from_catalog(vlyget, app, screen);
        }
        status => status?,
    };
    let (app, header) = (&status.app, &status.app.active.header);
    screen.say(format!("{} {}", header.name, version_text(&status)));
    screen.say(format!("  {}", header.description));
    let mut facts = vec![("Homepage", header.homepage.clone()), ("License", header.license.clone())];
    let source = app.active.source.as_ref();
    facts.push(match source {
        Some(repo) if vlyget.is_approved(id, source) => ("From", format!("{repo}, which is in the catalog")),
        Some(repo) => ("From", repo.to_string()),
        None => ("From", "a file".into()),
    });
    facts.push(("Installed", format!("{} in {}", app.installed.day(), vlyget.places.current(id).display())));
    if let Some(previous) = &app.previous {
        facts.push(("Previous", format!("{} (vlyget rollback {id})", previous.version)));
    }
    if !app.setup.commands.is_empty() {
        facts.push(("Commands", app.setup.commands.keys().cloned().collect::<Vec<_>>().join(", ")));
    }
    if header.updates_itself() {
        facts.push(("Updates", "It can also update itself".into()));
    }
    let notes = notes(&status);
    if !notes.is_empty() {
        facts.push(("State", notes.join(", ")));
    }
    facts.iter().for_each(|(name, value)| screen.say(format!("  {name:<10} {value}")));
    warn_about_blocked(std::slice::from_ref(&status), screen);
    screen.set("app", to_json(&status));
    screen.set("details", json!(header));
    Ok(())
}

fn inspect(vlyget: &VlyGet, path: &str, screen: &mut Screen) -> Result<()> {
    let package = vlyget.open(Path::new(path)).and_then(|package| package.check().map(|()| package));
    let package = package.map_err(|error| match error.kind {
        Kind::Damaged => Error { what: format!("{path} CAN'T BE USED. {}", error.what), ..error },
        _ => error,
    })?;
    let header = &package.header;
    screen.say(format!("{path} is complete and not damaged. That doesn't show who made it."));
    screen.say(format!("\n{} {} ({})", header.name, header.version, header.id));
    screen.say(format!("  {}", header.description));
    screen.say(format!("  Homepage   {}", header.homepage));
    screen.say(format!("  License    {}", header.license));
    screen.say(format!("  SHA-256    {}", package.sha256()?));
    screen.say(format!(
        "\nFiles ({} in this package, {} installed):",
        show::size(package.size),
        show::size(header.size())
    ));
    header.files.iter().for_each(|file| screen.say(format!("  {:>9}  {}", show::size(file.size), file.path)));
    let setup = vlyget.look(&package).map(|look| look.setup.describe(&vlyget.places, header));
    match setup {
        Ok(setup) => {
            screen.say("\nVlyGet would:");
            setup.iter().for_each(|line| screen.say(format!("  - {line}")));
        }
        Err(error) => screen.warn(&error.what),
    }
    match vlyget.advice(&header.id, None, header.version) {
        Advice::Newer(newer) => screen.warn(&format!("There's a newer version, {newer}.")),
        Advice::Blocked { reason, .. } => {
            screen.warn(&format!("This version is blocked, so it can't be installed: {reason}"));
        }
        Advice::Unchecked(why) => {
            screen.warn(&format!("VlyGet couldn't check whether this version is outdated or blocked: {why}."));
        }
        Advice::NotListed | Advice::Newest => {}
    }
    if !header.changes.is_empty() {
        screen.say("\nWhat the app does, according to its developer:");
        header.changes.iter().for_each(|line| screen.say(format!("  - {line}")));
    }
    screen.set("sha256", package.sha256()?.into());
    screen.set("size", package.size.into());
    screen.set("details", json!(header));
    Ok(())
}

fn unpack(vlyget: &VlyGet, path: &str, folder: &str, screen: &mut Screen) -> Result<()> {
    let package = vlyget.open(Path::new(path))?;
    package.unpack_for_user(Path::new(folder), screen)?;
    screen.say(format!("Unpacked {} {} to {folder}. It isn't installed.", package.header.name, package.header.version));
    screen.set("folder", folder.into());
    Ok(())
}
