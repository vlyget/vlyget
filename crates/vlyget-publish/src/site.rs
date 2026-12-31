//! The website: plain pages from the catalog, without scripts or anything from elsewhere.

use std::path::Path;
use vlyget_core::catalog::{Catalog, Listed};
use vlyget_core::places::{INSTALLER_URL, OWN_ID};
use vlyget_core::{Error, Kind, Result};

/// Shows that a folder is one of these, and can be made again.
const MARK: &str = ".vlyget-site";
/// Even if something got past the escaping, a browser wouldn't run it or load it.
const POLICY: &str = "default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'";

pub fn make(catalog: &Path, out: &Path) -> Result<()> {
    let mut catalog = crate::catalog::read(catalog)?;
    catalog.apps.retain(|app| app.blocked.is_none());
    let is_empty = !out.exists() || std::fs::read_dir(out).is_ok_and(|mut entries| entries.next().is_none());
    if !is_empty && !out.join(MARK).exists() {
        let what = format!("{} has something else in it.", out.display());
        return Err(Error::new(Kind::Conflict, what, "Choose a new folder with --out."));
    }
    let write = || {
        std::fs::create_dir_all(out)?;
        std::fs::write(out.join(MARK), "Made by vlyget-publish. Everything in apps is made again each time.\n")?;
        // Pages of apps that are gone shouldn't stay.
        match std::fs::remove_dir_all(out.join("apps")) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        std::fs::create_dir_all(out.join("apps"))?;
        std::fs::write(out.join("style.css"), include_str!("site.css"))?;
        std::fs::write(out.join("index.html"), index(&catalog))?;
        for app in &catalog.apps {
            std::fs::write(out.join("apps").join(format!("{}.html", app.id)), page(app))?;
        }
        Ok(())
    };
    write()
        .map_err(|error: std::io::Error| Error::failed(format!("Could not make the website: {error}"), "Try again."))?;
    println!("Made {} pages in {}.", catalog.apps.len() + 1, out.display());
    println!("Upload everything in there to where the website is.");
    Ok(())
}

/// All text from the catalog goes through this.
fn escape(text: &str) -> String {
    let mut safe = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            c => safe.push(c),
        }
    }
    safe
}

/// `root` is how to get from this page to the start.
fn layout(title: &str, description: &str, root: &str, content: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{POLICY}\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <meta name=\"referrer\" content=\"no-referrer\">\n\
         <meta name=\"description\" content=\"{}\">\n<title>{}</title>\n\
         <link rel=\"stylesheet\" href=\"{root}style.css\">\n</head>\n<body>\n{content}</body>\n</html>\n",
        escape(description),
        escape(title),
    )
}

fn icon(app: &Listed) -> String {
    let letter = app.name.chars().next().unwrap_or('?').to_uppercase().to_string();
    format!("<span class=\"icon letter\" aria-hidden=\"true\">{}</span>", escape(&letter))
}

fn index(catalog: &Catalog) -> String {
    let mut apps: Vec<&Listed> = catalog.apps.iter().collect();
    apps.sort_by_key(|app| app.name.to_lowercase());
    let item = |app: &&Listed| {
        format!(
            "<li><a href=\"apps/{}.html\">{}<span class=\"about\"><strong>{}</strong>{}</span></a></li>\n",
            app.id,
            icon(app),
            escape(&app.name),
            escape(&app.description),
        )
    };
    let items: String = apps.iter().map(item).collect();
    let content = format!(
        "<header>\n<h1>Apps in VlyGet's catalog</h1>\n<p class=\"soft\">For Windows. Each was looked at before it was \
         added, but not each of its versions.</p>\n</header>\n<main>\n<ul class=\"apps\">\n{items}</ul>\n</main>\n"
    );
    layout("Apps in VlyGet's catalog", "Windows apps that can be installed by name with VlyGet.", "", &content)
}

/// For someone without VlyGet. The names of apps after it are installed as well, which `| iex` can't do.
fn first_command(app: &Listed) -> String {
    if app.id == OWN_ID {
        format!("irm {INSTALLER_URL} | iex")
    } else {
        format!("& ([scriptblock]::Create((irm {INSTALLER_URL}))) {}", app.id)
    }
}

fn install(app: &Listed) -> String {
    let command = |text: &str, command: &str| format!("<p>{text}</p>\n<pre><code>{}</code></pre>\n", escape(command));
    let first = first_command(app);
    if app.id == OWN_ID {
        let known = command("If you already have it:", "vlyget self-update");
        return command("Open PowerShell and run this:", &first) + &known;
    }
    let name = escape(&app.name);
    let known = command("If you have VlyGet, in a terminal:", &format!("vlyget install {}", app.id));
    let text = format!("If you don't, open PowerShell and run this. It installs VlyGet, and then {name}:");
    known + &command(&text, &first)
}

fn page(app: &Listed) -> String {
    let repo = escape(&app.repo.to_string());
    let content = format!(
        "<header>\n<a href=\"../index.html\">All apps</a>\n<div class=\"top\">{}<div><h1>{}</h1>\n\
         <p class=\"soft\">{}</p></div></div>\n</header>\n<main>\n<h2>Install</h2>\n{}\
         <h2>Where it's from</h2>\n<p><a href=\"{repo}\">{}</a>, with <a href=\"{repo}/releases\">all of its versions</a>.</p>\n</main>\n\
         <footer>Before it installs something, VlyGet shows what it will do, and what the developer says the app changes. \
         Windows may also warn about an app that it doesn't know.</footer>\n",
        icon(app),
        escape(&app.name),
        escape(&app.description),
        install(app),
        repo.trim_start_matches("https://"),
    );
    layout(&format!("{} for Windows", app.name), &app.description, "../", &content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_the_catalog_stays_text() {
        let evil = "<script>alert(1)</script>\"'&";
        let app: Listed = serde_json::from_value(serde_json::json!({
            "id": "app", "name": evil, "description": evil, "repo": "https://github.com/a/b",
        }))
        .unwrap();
        for html in [page(&app), index(&Catalog { schema: 1, apps: vec![app.clone()] })] {
            assert!(!html.contains("<script") && !html.contains("\"'&\"") && html.contains("&lt;script&gt;"), "{html}");
        }
        assert_eq!(escape(evil), "&lt;script&gt;alert(1)&lt;/script&gt;&quot;&#39;&amp;");
    }
}
