// Gupax
//
// Copyright (c) 2024-2025 Cyrix126
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

use jiff::{civil::Date, tz::TimeZone};
use pulldown_cmark::{Event, Options, Parser, Tag};

use crate::components::update::Release;

// The Markdown options that the viewer uses.
const OPTIONS: Options = Options::ENABLE_TABLES
    .union(Options::ENABLE_TASKLISTS)
    .union(Options::ENABLE_STRIKETHROUGH)
    .union(Options::ENABLE_FOOTNOTES)
    .union(Options::ENABLE_DEFINITION_LIST);

pub struct Changelog {
    pub binary: String,
    pub version: String,
    pub date: Date,
    pub parts: Vec<Part>,
}

/// A part of the release notes, drawn on its own.
pub struct Part {
    pub notes: String,
    /// It can be wider than the page.
    pub wide: bool,
}

impl Changelog {
    pub fn new(binary: &str, release: &Release) -> Self {
        Self {
            binary: binary.to_owned(),
            version: release.tag_name.clone(),
            date: release.published_at.to_zoned(TimeZone::UTC).date(),
            parts: parts(&with_links(&release.body)),
        }
    }
}

// Makes the bare links of release notes clickable. The viewer wraps a clickable link. A long bare
// one goes past the edge of the page.
fn with_links(notes: &str) -> String {
    let parts = Parser::new_ext(notes, OPTIONS).into_offset_iter();
    let definitions = parts.reference_definitions().iter();
    let mut kept: Vec<_> = definitions.map(|(_, link)| link.span.clone()).collect();
    kept.extend(parts.filter_map(|(event, range)| match event {
        Event::Start(Tag::CodeBlock(_) | Tag::Link { .. } | Tag::Image { .. }) => Some(range),
        Event::Code(_) | Event::Html(_) | Event::InlineHtml(_) => Some(range),
        _ => None,
    }));
    let links = crate::regex::LINK.replace_all(notes, |link: &regex::Captures| {
        let link = link.get(0).unwrap();
        if kept.iter().any(|range| range.contains(&link.start())) {
            link.as_str().to_owned()
        } else {
            format!("<{}>", link.as_str())
        }
    });
    links.into_owned()
}

// Splits release notes into texts and blocks that can be wider than the page. When they are drawn
// together, a wide table widens the text after it, and the code of a list goes beside its item.
fn parts(notes: &str) -> Vec<Part> {
    let events = Parser::new_ext(notes, OPTIONS).into_offset_iter();
    // Each part gets all the link definitions of the notes.
    let definitions = events.reference_definitions().iter();
    let definitions: Vec<_> = definitions
        .map(|link| &notes[link.1.span.clone()])
        .collect();
    let definitions = definitions.join("\n");
    let part = |wide, text: &str| Part {
        notes: format!("{text}\n\n{definitions}"),
        wide,
    };
    let mut parts = vec![];
    let mut end = 0;
    // The outermost list, quote or table that the parser is in.
    let mut block = 0..0;
    for (event, range) in events {
        let Event::Start(tag) = event else { continue };
        let start = range.start;
        if start >= block.end {
            block = range;
        }
        let wide = match tag {
            Tag::Table(_) => true,
            Tag::CodeBlock(_) => start > block.start,
            _ => false,
        };
        if wide && block.start >= end {
            parts.push(part(false, &notes[end..block.start]));
            parts.push(part(true, &notes[block.clone()]));
            end = block.end;
        }
    }
    parts.push(part(false, &notes[end..]));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINK: &str = "https://github.com/gupax-io/gupax/compare/v2.0.0-rc2...v2.0.0-rc3";

    #[test]
    fn a_bare_link_can_be_clicked() {
        let notes = format!("**Full Changelog**: {LINK}.\n* {LINK}\n* `code` in {LINK}\n");
        let link = format!("<{LINK}>");
        let shown = format!("**Full Changelog**: {link}.\n* {link}\n* `code` in {link}\n");
        assert_eq!(with_links(&notes), shown);
    }

    #[test]
    fn a_bare_link_ends_before_what_surrounds_it() {
        let notes = format!("\"{LINK}\", ({LINK}), ~~{LINK}~~ and {LINK}…");
        let shown = format!("\"<{LINK}>\", (<{LINK}>), ~~<{LINK}>~~ and <{LINK}>…");
        assert_eq!(with_links(&notes), shown);
    }

    #[test]
    fn a_bare_link_of_a_table_ends_with_its_cell() {
        let table = "|system|file|\n|---|---|\n|linux|";
        let shown = format!("{table}<{LINK}>|\n");
        assert_eq!(with_links(&format!("{table}{LINK}|\n")), shown);
    }

    #[test]
    fn a_bare_link_of_a_footnote_can_be_clicked() {
        let shown = with_links(&format!("a[^1]\n\n[^1]: {LINK}"));
        assert_eq!(shown, format!("a[^1]\n\n[^1]: <{LINK}>"));
    }

    #[test]
    fn a_link_in_code_stays_as_it_is() {
        let notes = format!("```\ngit clone {LINK}\n```\n\n    git clone {LINK}\n\n`{LINK}`");
        assert_eq!(with_links(&notes), notes);
    }

    #[test]
    fn tables_stand_apart_with_the_definitions_of_their_links() {
        let table = "| a |\n| --- |\n| [b][1] |\n";
        let notes = format!("Before\n\n{table}\nAfter\n\n[1]: {LINK}");
        let parts = parts(&notes);
        let kinds: Vec<bool> = parts.iter().map(|part| part.wide).collect();
        assert_eq!(kinds, [false, true, false]);
        assert!(parts[0].notes.starts_with("Before"));
        assert_eq!(parts[1].notes, format!("{table}\n\n[1]: {LINK}"));
        assert!(parts[2].notes.trim_start().starts_with("After"));
    }

    #[test]
    fn table_of_a_list_stays_in_its_list() {
        let list = "  * a\n\n\t| b |\n\t| --- |\n\t| c |\n  * d\n";
        let parts = parts(&format!("Before\n\n{list}\nAfter"));
        let kinds: Vec<bool> = parts.iter().map(|part| part.wide).collect();
        assert_eq!(kinds, [false, true, false]);
        assert_eq!(parts[1].notes.trim_end(), list.trim_end());
        assert_eq!(parts[2].notes.trim(), "After");
    }

    #[test]
    fn code_of_a_list_stands_apart_with_its_list() {
        let list = "* a\n  ```\n  b\n  ```\n";
        let parts = parts(&format!("```\nc\n```\n\n{list}"));
        let kinds: Vec<bool> = parts.iter().map(|part| part.wide).collect();
        assert_eq!(kinds, [false, true, false]);
        assert_eq!(parts[1].notes.trim_end(), list.trim_end());
    }

    #[test]
    fn tables_of_a_list_stay_in_one_part() {
        let table = "\t| b |\n\t| --- |\n\t| c |\n";
        let list = format!("* a\n\n{table}\n* d\n\n{table}");
        let parts = parts(&format!("Before\n\n{list}\nAfter"));
        let kinds: Vec<bool> = parts.iter().map(|part| part.wide).collect();
        assert_eq!(kinds, [false, true, false]);
    }

    #[test]
    fn a_link_with_a_text_stays_as_it_is() {
        let notes = format!("[the changes]({LINK}) ![{LINK}]({LINK}) [all][1]\n\n[1]: {LINK}");
        assert_eq!(with_links(&notes), notes);
    }

    #[test]
    fn a_changelog_shows_the_day_of_its_release() {
        let release = r#"{"tag_name": "v2.0.1", "prerelease": false, "body": "", "published_at": "2026-12-18T23:59:59Z"}"#;
        let release: Release = serde_json::from_str(release).unwrap();
        let changelog = Changelog::new("gupax", &release);
        assert_eq!(changelog.date.to_string(), "2026-12-18");
    }
}
