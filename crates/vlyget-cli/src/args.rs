//! What was typed after `vlyget`.

use lexopt::prelude::*;
use vlyget_core::{Error, Kind, Result};

pub const HELP: &str = "\
VlyGet installs and updates Windows apps from their repositories on GitHub.

  vlyget search [TEXT]           Look for apps in the catalog, which were all approved
  vlyget info APP                Show more about an app
  vlyget install APP...          Install apps by name, by address or from .vly files. APP@1.2.3 for a version
  vlyget https://github.com/...  Short for: vlyget install https://github.com/...
  vlyget update                  Show which apps have a newer version
  vlyget update APP | --all      Update one app, or all of them
  vlyget uninstall APP           Remove an app. Its settings stay, unless you add --purge
  vlyget list                    Show what's installed
  vlyget rollback APP            Go back to the version before this one
  vlyget pin APP                 Make update leave an app alone, until: vlyget unpin APP
  vlyget refresh                 Get the newest catalog now
  vlyget export FILE             Save which apps are installed, with their pins
  vlyget import FILE             Install the apps from such a list
  vlyget inspect FILE.vly        Check a file and show what's in it
  vlyget unpack FILE.vly FOLDER  Get the files out without installing them
  vlyget doctor [--fix]          Look for problems, and repair what's safe to repair
  vlyget self-update             Update VlyGet itself

  -y, --yes       Don't ask, and carry on
  --dry-run       Show what would happen, and change nothing
  --json          For scripts: print only JSON
  -q, --quiet     Only print warnings and errors
  --force         End an app that doesn't close when it's asked to
  --allow-older   Install a version that's older than the installed one
  --repair        Install the same version again
  --keep-both     Install although there's a copy that isn't from VlyGet
  --purge         With uninstall: also delete the app's settings
  --keep-apps     With \"uninstall vlyget\": keep the apps that it installed
";

/// For commands that take any number of values.
const MANY: usize = usize::MAX;

struct Command {
    name: &'static str,
    /// How many values it needs, at least and at most.
    values: (usize, usize),
    /// Besides --json and --quiet.
    options: &'static [&'static str],
}

const fn command(name: &'static str, least: usize, most: usize, options: &'static [&'static str]) -> Command {
    Command { name, values: (least, most), options }
}

const COMMANDS: &[Command] = &[
    command("search", 0, MANY, &[]),
    command("info", 1, 1, &[]),
    command("install", 1, MANY, &["yes", "dry-run", "force", "allow-older", "repair", "keep-both"]),
    command("update", 0, 1, &["yes", "dry-run", "force", "allow-older", "all"]),
    command("uninstall", 1, 1, &["yes", "dry-run", "force", "purge", "keep-apps"]),
    command("list", 0, 0, &[]),
    command("rollback", 1, 1, &["yes", "dry-run", "force"]),
    command("pin", 1, 1, &[]),
    command("unpin", 1, 1, &[]),
    command("refresh", 0, 0, &[]),
    command("export", 1, 1, &["yes"]),
    command("import", 1, 1, &["yes", "dry-run", "force"]),
    command("inspect", 1, 1, &[]),
    command("unpack", 2, 2, &[]),
    command("doctor", 0, 0, &["fix"]),
    command("self-update", 0, 0, &["yes", "dry-run"]),
    command("help", 0, 0, &[]),
    command("version", 0, 0, &[]),
];

const OPTIONS: &[&str] = &[
    "yes",
    "quiet",
    "help",
    "version",
    "json",
    "dry-run",
    "force",
    "allow-older",
    "repair",
    "keep-both",
    "purge",
    "all",
    "fix",
    "keep-apps",
];

#[derive(Debug, Default)]
pub struct Args {
    pub command: String,
    pub values: Vec<String>,
    pub json: bool,
    pub quiet: bool,
    pub yes: bool,
    pub dry_run: bool,
    pub force: bool,
    pub allow_older: bool,
    pub repair: bool,
    pub keep_both: bool,
    pub purge: bool,
    pub all: bool,
    pub fix: bool,
    pub keep_apps: bool,
}

impl Args {
    pub fn read() -> Result<Self> {
        Self::parse(lexopt::Parser::from_env()).map_err(|problem| {
            Error::new(Kind::Usage, format!("{problem}."), "To see what VlyGet can do, run: vlyget help")
        })
    }

    fn parse(mut parser: lexopt::Parser) -> std::result::Result<Self, String> {
        let mut args = Self::default();
        let mut used = Vec::new();
        while let Some(arg) = parser.next().map_err(|error| error.to_string())? {
            used.push(match arg {
                Short('y') => "yes",
                Short('q') => "quiet",
                Short('h') => "help",
                Short('V') => "version",
                Short(name) => return Err(format!("There's no option -{name}")),
                Long(name) => *OPTIONS
                    .iter()
                    .find(|known| **known == name)
                    .ok_or_else(|| format!("There's no option --{name}"))?,
                Value(value) => {
                    let value = value.string().map_err(|error| error.to_string())?;
                    if args.command.is_empty() && vlyget_core::github::is_address(&value) {
                        args.command = "install".into();
                        args.values.push(value)
                    } else if args.command.is_empty() {
                        args.command = value
                    } else {
                        args.values.push(value)
                    }
                    continue;
                }
            });
        }
        let has = |option| used.contains(&option);
        args.json = has("json");
        args.quiet = has("quiet");
        args.yes = has("yes");
        args.dry_run = has("dry-run");
        args.force = has("force");
        args.allow_older = has("allow-older");
        args.repair = has("repair");
        args.keep_both = has("keep-both");
        args.purge = has("purge");
        args.all = has("all");
        args.fix = has("fix");
        args.keep_apps = has("keep-apps");
        if has("help") || has("version") || args.command.is_empty() {
            args.command = if has("version") { "version" } else { "help" }.into();
            args.values.clear();
            return Ok(args);
        }

        let command = COMMANDS.iter().find(|command| command.name == args.command);
        let command = command.ok_or_else(|| format!("There's no command {:?}", args.command))?;
        let name = command.name;
        if let Some(option) =
            used.iter().find(|used| !["json", "quiet"].contains(used) && !command.options.contains(used))
        {
            return Err(format!("\"vlyget {name}\" has no option --{option}"));
        }
        let (least, most) = command.values;
        if !(least..=most).contains(&args.values.len()) {
            let needs = match (least, most) {
                (_, 0) => "nothing",
                (0, _) => "at most one name",
                (_, 2) => "a file and a folder",
                _ => "a name or a file",
            };
            return Err(format!("\"vlyget {name}\" needs {needs} after it"));
        }
        if args.all && !args.values.is_empty() {
            return Err("\"vlyget update\" needs a name or --all, and not both".into());
        }
        Ok(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> std::result::Result<Args, String> {
        Args::parse(lexopt::Parser::from_args(line.split_whitespace()))
    }

    #[test]
    fn commands_and_options() {
        let args = parse("install a.vly b -y --json").unwrap();
        assert!(args.command == "install" && args.values == ["a.vly", "b"] && args.yes && args.json && !args.quiet);
        let args = parse("https://github.com/a/b -y").unwrap();
        assert!(args.command == "install" && args.values == ["https://github.com/a/b"] && args.yes);
        assert_eq!(parse("").unwrap().command, "help");
        assert_eq!(parse("install --help").unwrap().command, "help");
        assert_eq!(parse("--version").unwrap().command, "version");
        assert!(parse("update").is_ok() && parse("update --all").unwrap().all && parse("search a b").is_ok());
        for wrong in [
            "install",
            "list a",
            "list --yes",
            "uninstall a --repair",
            "uninstall a b",
            "update a b",
            "update a --all",
            "pin",
            "unpack a",
            "other",
            "install a --nope",
            "-x",
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_help_has_everything() {
        for command in COMMANDS.iter().filter(|command| !["help", "version"].contains(&command.name)) {
            assert!(HELP.contains(&format!("vlyget {}", command.name)), "{}", command.name);
        }
        for option in OPTIONS.iter().filter(|option| !["help", "version"].contains(option)) {
            assert!(HELP.contains(&format!("--{option}")), "{option}");
        }
    }
}
