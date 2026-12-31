//! What was typed after `vlyget`.

use lexopt::prelude::*;
use vlyget_core::{Error, Kind, Result};

pub const HELP: &str = "\
VlyGet installs and updates vlyth's apps.

  vlyget install FILE.vly        Install or update an app from a file
  vlyget uninstall APP           Remove an app. Its settings stay, unless you add --purge
  vlyget rollback APP            Go back to the version before this one
  vlyget list                    Show what's installed
  vlyget info APP                Show more about an installed app
  vlyget inspect FILE.vly        Check a file and show what's in it
  vlyget unpack FILE.vly FOLDER  Get the files out without installing them

  -y, --yes       Don't ask, and carry on
  --dry-run       Show what would happen, and change nothing
  --json          For scripts: print only JSON
  -q, --quiet     Only print warnings and errors
  --force         End an app that doesn't close when it's asked to
  --allow-older   Install a version that's older than the installed one
  --repair        Install the same version again
  --keep-both     Install although there's a copy that isn't from VlyGet
  --purge         With uninstall: also delete the app's settings
";

/// Each command, how many values it needs, and which options it has besides --json and --quiet.
const COMMANDS: &[(&str, usize, &[&str])] = &[
    ("install", 1, &["yes", "dry-run", "force", "allow-older", "repair", "keep-both"]),
    ("uninstall", 1, &["yes", "dry-run", "force", "purge"]),
    ("rollback", 1, &["yes", "dry-run", "force"]),
    ("list", 0, &[]),
    ("info", 1, &[]),
    ("inspect", 1, &[]),
    ("unpack", 2, &[]),
    ("help", 0, &[]),
    ("version", 0, &[]),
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
        let (mut is_help, mut is_version) = (false, false);
        while let Some(arg) = parser.next().map_err(|error| error.to_string())? {
            let option = match arg {
                Short('y') => "yes",
                Short('q') => "quiet",
                Short('h') => "help",
                Short('V') => "version",
                Long(name) => {
                    let known = [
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
                    ];
                    *known.iter().find(|known| **known == name).ok_or_else(|| format!("There's no option --{name}"))?
                }
                Value(value) => {
                    let value = value.string().map_err(|error| error.to_string())?;
                    if args.command.is_empty() {
                        args.command = value
                    } else {
                        args.values.push(value)
                    }
                    continue;
                }
                Short(name) => return Err(format!("There's no option -{name}")),
            };
            match option {
                "yes" => args.yes = true,
                "quiet" => args.quiet = true,
                "json" => args.json = true,
                "dry-run" => args.dry_run = true,
                "force" => args.force = true,
                "allow-older" => args.allow_older = true,
                "repair" => args.repair = true,
                "keep-both" => args.keep_both = true,
                "purge" => args.purge = true,
                "help" => is_help = true,
                _ => is_version = true,
            }
            used.push(option);
        }
        if is_help || is_version || args.command.is_empty() {
            args.command = if is_version { "version" } else { "help" }.into();
            args.values.clear();
            return Ok(args);
        }
        let (name, count, options) = COMMANDS
            .iter()
            .find(|(name, ..)| *name == args.command)
            .ok_or_else(|| format!("There's no command {:?}", args.command))?;
        if let Some(option) = used.iter().find(|used| !["json", "quiet"].contains(used) && !options.contains(used)) {
            return Err(format!("\"vlyget {name}\" has no option --{option}"));
        }
        if args.values.len() != *count {
            let needs = ["nothing", "one name or file", "a file and a folder"][*count];
            return Err(format!("\"vlyget {name}\" needs {needs} after it"));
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
        let args = parse("install a.vly -y --json").unwrap();
        assert!(args.command == "install" && args.values == ["a.vly"] && args.yes && args.json && !args.quiet);
        assert_eq!(parse("").unwrap().command, "help");
        assert_eq!(parse("install --help").unwrap().command, "help");
        assert_eq!(parse("--version").unwrap().command, "version");
        for wrong in [
            "install",
            "install a b",
            "list a",
            "list --yes",
            "uninstall a --repair",
            "other",
            "install a --nope",
            "-x",
        ] {
            assert!(parse(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn the_help_has_every_command() {
        for (name, ..) in &COMMANDS[..COMMANDS.len() - 2] {
            assert!(HELP.contains(&format!("vlyget {name}")), "{name}");
        }
    }
}
