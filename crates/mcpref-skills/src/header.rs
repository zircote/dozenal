//! The header of a `SKILL.md`, between two lines of `---`.

use rmcp::model::SkillFrontmatter;

/// The most characters that Agent Skills allows in a description.
const LONGEST_DESCRIPTION: usize = 1024;

/// Reads the header, with every field that the author wrote. `folder` is the name of the skill's folder.
pub fn read(file: &[u8], folder: &str) -> Result<SkillFrontmatter, String> {
    let file = std::str::from_utf8(file).map_err(|_| "it is not UTF-8")?;
    // Some editors put this mark first. The file is still served with it, because its digest covers it.
    let file = file.strip_prefix('\u{feff}').unwrap_or(file);
    let yaml =
        between_lines(file).ok_or("it has to start with a header between two lines of '---'")?;
    // The empty line stands for the first `---`, so that a message gives the line in the file.
    let header: SkillFrontmatter = yaml_serde::from_str(&format!("\n{yaml}"))
        .map_err(|error| format!("in its header: {error}"))?;
    if header.name != folder {
        let name = header.name.escape_debug();
        return Err(format!(
            "its name is '{name}', and has to be that of its folder"
        ));
    }
    let length = header.description.chars().count();
    if header.description.trim().is_empty() || length > LONGEST_DESCRIPTION {
        return Err(format!(
            "its description has {length} characters; use 1 to {LONGEST_DESCRIPTION}, and not only spaces"
        ));
    }
    Ok(header)
}

fn between_lines(file: &str) -> Option<&str> {
    let mut lines = file.split_inclusive('\n');
    let start = lines.next().filter(|line| line.trim_end() == "---")?.len();
    let mut end = start;
    for line in lines {
        if line.trim_end() == "---" {
            return file.get(start..end);
        }
        end += line.len();
    }
    None
}
