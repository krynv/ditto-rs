//! What Ditto does with clips and groups besides copying and pasting them.
//!
//! * [`drag`]: dragging clips out of the window (`CQPasteWnd::OnBegindrag`, `COleClipSource`).
//! * [`file_contents`]: keeping copied files themselves in the history (`CClip::AddFileDataToData`).
//! * [`data_items`]: what every clip is made of, for "Delete Clip Data" (`CDeleteClipData`).
//! * `list`: the group that was open last, the past searches and the number of the next dragged file.

use serde::{Deserialize, Serialize};

#[cfg(feature = "store")]
pub mod data_items;
pub mod drag;
pub mod file_contents;
#[cfg(feature = "store")]
mod list;

/// The `clip_tools` field of [`crate::Settings`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClipToolsSettings {
    /// "Add file drop when dragging clips": what is dragged out of the window can be dropped as a
    /// file where files are taken, although it is none (Ditto `AddCFHDROP_OnDrag` = TRUE).
    pub file_drop_on_drag: bool,
    /// Files of this many bytes or more are not imported (Ditto `MaxFileContentsSize` = 64000000).
    /// Not shown in the options.
    pub max_file_contents_size: u64,
    /// The number of the next file that a drag makes of a clip (Ditto `DragId`, which is kept with
    /// the options: it goes on counting whichever history is open).
    pub drag_number: u32,
}

impl Default for ClipToolsSettings {
    fn default() -> Self {
        Self { file_drop_on_drag: true, max_file_contents_size: 64_000_000, drag_number: 1 }
    }
}

// ---- past searches ----------------------------------------------------------------------------

/// How many searches are remembered (Ditto: `LIST_MAX_COUNT`).
pub const MAX_PAST_SEARCHES: usize = 10;
/// How much of a search is remembered (Ditto: `MAX_SAVED_SEARCH_LENGTH`).
pub const MAX_PAST_SEARCH_CHARS: usize = 50;

fn shortened(text: &str) -> &str {
    crate::text::truncate_chars(text, MAX_PAST_SEARCH_CHARS)
}

/// Remember a search: the last one is at the end (Ditto: `CSymbolEdit::AddToSearchHistory`). As
/// there, a full list makes room first, also for a search that is in it already.
pub fn add_past_search(searches: &mut Vec<String>, text: &str) {
    let text = shortened(text);
    if text.is_empty() {
        return;
    }
    if searches.len() >= MAX_PAST_SEARCHES {
        searches.remove(0);
    }
    searches.retain(|past| past != text);
    searches.push(text.to_string());
}

/// A list of past searches that was kept, as it can be used.
pub fn usable_past_searches(searches: Vec<String>) -> Vec<String> {
    searches.iter().map(|text| shortened(text).to_string()).filter(|text| !text.is_empty()).take(MAX_PAST_SEARCHES).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Settings;

    #[test]
    fn the_defaults_are_those_of_ditto() {
        let settings = Settings::default().clip_tools;
        assert!(settings.file_drop_on_drag);
        assert_eq!(settings.max_file_contents_size, 64_000_000);
        // Settings of an earlier version say nothing of it, or not everything.
        let old: Settings = serde_json::from_str(r#"{"max_entries": 7}"#).unwrap();
        assert_eq!((old.clip_tools, old.max_entries), (ClipToolsSettings::default(), 7));
        let part: Settings = serde_json::from_str(r#"{"clip_tools": {"file_drop_on_drag": false, "later": 1}}"#).unwrap();
        assert_eq!(part.clip_tools, ClipToolsSettings { file_drop_on_drag: false, ..Default::default() });
    }

    #[test]
    fn searches_are_remembered_once_and_the_last_one_last() {
        let mut searches = Vec::new();
        for text in ["one", "two", "", "one"] {
            add_past_search(&mut searches, text);
        }
        assert_eq!(searches, ["two", "one"]);
        let mut full: Vec<String> = (0..10).map(|n| n.to_string()).collect();
        add_past_search(&mut full, "new");
        assert_eq!((full.len(), full[0].as_str(), full[9].as_str()), (10, "1", "new"));
        // As in Ditto, one that is there already costs a full list its oldest search.
        add_past_search(&mut full, "5");
        assert_eq!((full.len(), full[0].as_str(), full[8].as_str()), (9, "2", "5"));
    }

    #[test]
    fn only_the_beginning_of_a_long_search_is_remembered() {
        let mut searches = Vec::new();
        add_past_search(&mut searches, &"ä".repeat(80));
        assert_eq!(searches, ["ä".repeat(50)]);
        assert_eq!(usable_past_searches(vec!["x".repeat(60), String::new(), "y".into()]), ["x".repeat(50), "y".into()]);
        assert_eq!(usable_past_searches(vec!["z".into(); 30]).len(), 10);
    }
}
