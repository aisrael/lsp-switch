//! Selects the language of a project.

use std::path::Path;

use crate::schema::Config;

/// Returns the name of the language to serve.
///
/// This is the configured language. Else, it is the language that has a root marker in
/// `directory` or in its nearest parent directory with a marker.
pub fn select_language<'a>(config: &'a Config, directory: &Path) -> Result<&'a str, String> {
    if let Some(name) = &config.language {
        return Ok(name);
    }
    for directory in directory.ancestors() {
        let names: Vec<&str> = config
            .languages
            .iter()
            .filter(|(_, language)| {
                let mut markers = language.root_markers.iter();
                markers.any(|marker| directory.join(marker).exists())
            })
            .map(|(name, _)| name.as_str())
            .collect();
        match names[..] {
            [] => {}
            [name] => return Ok(name),
            _ => {
                return Err(format!(
                    "{} has root markers of more than one language ({}): set `--language`",
                    directory.display(),
                    names.join(", ")
                ));
            }
        }
    }
    Err(format!(
        "no root marker of a language in {} or its parent directories: set `--language`",
        directory.display()
    ))
}
