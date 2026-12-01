//! What every clip is made of, for "Delete Clip Data" (Ditto: `CDeleteClipData`): the formats of
//! all clips with their sizes, so that what is large or old can be found and taken out. A clip of
//! which nothing is left goes with it.
//!
//! What is deleted here was picked item by item by the user and asked about: nothing protects a
//! clip from it, in Ditto as here. Groups are no items.

use std::collections::{BTreeSet, HashMap};

use rusqlite::{OptionalExtension, params};
use serde::Serialize;

use super::file_contents;
use crate::Result;
use crate::model::formats;
use crate::store::Store;

/// The clip an item belongs to: its id, title, quick paste text, when it was made and last used.
/// Written as a list, because there can be very many of them.
pub type ItemClip = (i64, String, Option<String>, i64, i64);

/// The items of all clips.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DataItems {
    pub clips: Vec<ItemClip>,
    /// The formats there are, in alphabetical order.
    pub formats: Vec<String>,
    /// Which of the clips, which of the formats and how many bytes. The largest is first (Ditto:
    /// `ORDER BY length(ooData) DESC`).
    pub items: Vec<(u32, u32, i64)>,
}

/// What has been deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Deleted {
    pub items: usize,
    /// Clips of which nothing was left.
    pub clips: usize,
    /// One of them had a hotkey.
    pub hotkeys: bool,
}

impl Store {
    /// Every format of every clip.
    pub fn data_items(&self) -> Result<DataItems> {
        let conn = self.connection();
        let mut clips: Vec<ItemClip> = Vec::new();
        let mut at: HashMap<i64, u32> = HashMap::new();
        let mut stmt = conn.prepare("SELECT id, description, quick_paste_text, created_at, last_used_at FROM clips ORDER BY id")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            at.insert(row.get(0)?, clips.len() as u32);
            clips.push((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?));
        }
        let mut stmt = conn.prepare("SELECT DISTINCT format FROM clip_data")?;
        let mut formats: Vec<String> = stmt.query_map([], |row| row.get(0))?.collect::<rusqlite::Result<_>>()?;
        formats.sort_by_cached_key(|name| (name.to_lowercase(), name.clone()));
        let format_at: HashMap<&str, u32> = formats.iter().enumerate().map(|(i, name)| (name.as_str(), i as u32)).collect();
        let mut stmt = conn.prepare("SELECT clip_id, format, length(data) FROM clip_data ORDER BY length(data) DESC, clip_id DESC, format")?;
        let mut rows = stmt.query([])?;
        let mut items = Vec::new();
        while let Some(row) = rows.next()? {
            let format: String = row.get(1)?;
            if let (Some(&clip), Some(&format)) = (at.get(&row.get(0)?), format_at.get(format.as_str())) {
                items.push((clip, format, row.get(2)?));
            }
        }
        drop(format_at);
        Ok(DataItems { clips, formats, items })
    }

    /// One format of a clip, if it is there.
    pub fn data_item(&self, id: i64, format: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.connection().query_row("SELECT data FROM clip_data WHERE clip_id = ?1 AND format = ?2", params![id, format], |row| row.get(0)).optional()?)
    }

    /// Delete items, each a clip and one of its formats (Ditto: `CDeleteClipData::ApplyDelete`).
    /// Those that are gone already are passed over.
    pub fn delete_data_items(&mut self, items: &[(i64, String)]) -> Result<Deleted> {
        let mut deleted = Deleted::default();
        let mut changed = BTreeSet::new();
        let tx = self.connection().unchecked_transaction()?;
        for (id, format) in items {
            let n = tx.execute("DELETE FROM clip_data WHERE clip_id = ?1 AND format = ?2", params![id, format])?;
            if n > 0 {
                deleted.items += n;
                changed.insert(*id);
            }
        }
        for id in changed {
            let left: i64 = tx.query_row("SELECT COUNT(*) FROM clip_data WHERE clip_id = ?1", [id], |row| row.get(0))?;
            if left == 0 {
                let hotkey: Option<Option<String>> = tx.query_row("SELECT hotkey FROM clips WHERE id = ?1", [id], |row| row.get(0)).optional()?;
                deleted.hotkeys |= hotkey.flatten().is_some();
                deleted.clips += tx.execute("DELETE FROM clips WHERE id = ?1", [id])?;
                continue;
            }
            // What the list knows of the clip follows. Its title stays, as in Ditto.
            let mut content = self.content(id)?;
            let (kind, names, size) = (content.kind(), content.format_names().join(","), content.total_size() as i64);
            let picture = content.has(formats::PNG);
            // Files that are kept with it have nothing to do with how it is found again.
            content.remove(file_contents::FORMAT);
            tx.execute(
                "UPDATE clips SET kind = ?1, formats = ?2, size_bytes = ?3, hash = ?4,
                                  thumbnail = CASE WHEN ?5 THEN thumbnail END, image_text = CASE WHEN ?5 THEN image_text END
                 WHERE id = ?6",
                params![kind.as_str(), names, size, content.content_hash(), picture, id],
            )?;
        }
        tx.commit()?;
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip_tools::file_contents::KeptFile;
    use crate::model::{ClipContent, ClipKind};
    use crate::store::{AddOptions, AddOutcome, ListScope, StickyOp};

    fn add(store: &mut Store, content: &ClipContent) -> i64 {
        store.add_clip(content, &AddOptions::default()).unwrap().id()
    }

    fn png() -> Vec<u8> {
        crate::imaging::encode_png(&image::DynamicImage::new_rgb8(4, 4)).unwrap()
    }

    fn items(store: &Store) -> Vec<(i64, String, i64)> {
        let all = store.data_items().unwrap();
        all.items.iter().map(|&(clip, format, size)| (all.clips[clip as usize].0, all.formats[format as usize].clone(), size)).collect()
    }

    fn pick(id: i64, format: &str) -> (i64, String) {
        (id, format.to_string())
    }

    #[test]
    fn every_format_of_every_clip_is_listed_the_largest_first() {
        let mut store = Store::open_in_memory().unwrap();
        assert_eq!(store.data_items().unwrap(), DataItems { clips: vec![], formats: vec![], items: vec![] });
        let a = add(&mut store, &ClipContent::from_text("12345").with(formats::HTML, b"<b>12345</b>".to_vec()));
        let b = add(&mut store, &ClipContent::from_text("123456789012345678"));
        store.set_quick_paste_text(b, Some("sig")).unwrap();
        let all = store.data_items().unwrap();
        assert_eq!(all.formats, ["html", "text"]);
        assert_eq!(items(&store), [pick3(b, "text", 18), pick3(a, "html", 12), pick3(a, "text", 5)]);
        let summary = store.summary(b).unwrap();
        assert!(all.clips.contains(&(b, "123456789012345678".into(), Some("sig".into()), summary.created_at, summary.last_used_at)));
        assert_eq!(store.data_item(a, "html").unwrap(), Some(b"<b>12345</b>".to_vec()));
        assert_eq!((store.data_item(a, "rtf").unwrap(), store.data_item(99, "text").unwrap()), (None, None));
    }

    fn pick3(id: i64, format: &str, size: i64) -> (i64, String, i64) {
        (id, format.to_string(), size)
    }

    #[test]
    fn a_clip_stays_as_long_as_something_of_it_is_left() {
        let mut store = Store::open_in_memory().unwrap();
        let rich = ClipContent::from_text("hi").with(formats::HTML, b"<b>hi</b>".to_vec()).with(formats::RTF, b"{\\rtf1 hi}".to_vec());
        let id = add(&mut store, &rich);
        store.set_description(id, "greeting").unwrap();
        assert_eq!(store.delete_data_items(&[pick(id, "html"), pick(id, "rtf")]).unwrap(), Deleted { items: 2, clips: 0, hotkeys: false });
        let summary = store.summary(id).unwrap();
        assert_eq!((summary.description.as_str(), summary.formats.clone(), summary.size_bytes), ("greeting", vec!["text".to_string()], 2));
        assert_eq!(store.content(id).unwrap(), ClipContent::from_text("hi"));
        // It is found again by what it is now.
        assert_eq!(store.add_clip(&ClipContent::from_text("hi"), &AddOptions::default()).unwrap(), AddOutcome::Duplicate(id));
        assert_eq!(store.delete_data_items(&[pick(id, "text")]).unwrap(), Deleted { items: 1, clips: 1, hotkeys: false });
        assert!(store.summary(id).is_err());
        // What is gone already is passed over.
        assert_eq!(store.delete_data_items(&[pick(id, "text"), pick(99, "png")]).unwrap(), Deleted::default());
        assert_eq!(store.delete_data_items(&[]).unwrap(), Deleted::default());
    }

    #[test]
    fn a_picture_that_is_taken_out_takes_its_thumbnail_and_its_words_with_it() {
        let mut store = Store::open_in_memory().unwrap();
        let picture = add(&mut store, &ClipContent::from_png(png()).with(formats::HTML, b"<img>".to_vec()));
        let job = store.next_image_to_read(&[]).unwrap().unwrap();
        store.set_image_text(picture, job.hash, "words").unwrap();
        store.delete_data_items(&[pick(picture, "html")]).unwrap();
        assert!(store.thumbnail(picture).unwrap().is_some());
        assert_eq!(store.image_text(picture).unwrap().as_deref(), Some("words"));
        let both = add(&mut store, &ClipContent::from_text("cells").with(formats::PNG, png()));
        assert_eq!(store.summary(both).unwrap().kind, ClipKind::Text);
        store.delete_data_items(&[pick(both, "text")]).unwrap();
        assert_eq!((store.summary(both).unwrap().kind, store.thumbnail(both).unwrap().is_some()), (ClipKind::Image, true));
        let other = add(&mut store, &ClipContent::from_text("other").with(formats::PNG, png()));
        store.delete_data_items(&[pick(other, "png")]).unwrap();
        assert_eq!((store.summary(other).unwrap().kind, store.thumbnail(other).unwrap()), (ClipKind::Text, None));
    }

    #[test]
    fn nothing_protects_a_clip_whose_data_was_picked() {
        let mut store = Store::open_in_memory().unwrap();
        let group = store.create_group("Work", None).unwrap();
        let ids: Vec<i64> = (0..4).map(|i| add(&mut store, &ClipContent::from_text(format!("clip {i}")))).collect();
        store.set_never_auto_delete(ids[0], true).unwrap();
        store.set_sticky(ids[1], StickyOp::Top, ListScope::Main).unwrap();
        store.move_to_group(&[ids[2]], Some(group)).unwrap();
        store.set_hotkey(ids[3], Some("Ctrl+Alt+1")).unwrap();
        store.set_copy_buffer(0, ids[0]).unwrap();
        assert_eq!(store.delete_data_items(&ids[..3].iter().map(|&id| pick(id, "text")).collect::<Vec<_>>()).unwrap(), Deleted { items: 3, clips: 3, hotkeys: false });
        assert_eq!(store.delete_data_items(&[pick(ids[3], "text")]).unwrap(), Deleted { items: 1, clips: 1, hotkeys: true });
        assert_eq!((store.count().unwrap(), store.copy_buffer_clip(0).unwrap()), (0, None));
        assert_eq!(store.groups().unwrap().len(), 1, "a group is no item");
    }

    #[test]
    fn files_that_are_kept_are_an_item_of_their_own() {
        let mut store = Store::open_in_memory().unwrap();
        let copy = ClipContent::from_files(&["/tmp/a.txt".into()]);
        let id = add(&mut store, &copy);
        store.keep_files(id, &[KeptFile::new("/tmp/a.txt", vec![7; 1000])], 500).unwrap();
        let listed = items(&store);
        assert_eq!((listed[0].1.as_str(), listed[0].2 > 1000, listed[1].1.as_str()), ("Ditto File Data", true, "files"));
        // Without its paths it still is a clip of files.
        store.delete_data_items(&[pick(id, "files")]).unwrap();
        assert_eq!((store.summary(id).unwrap().kind, store.content(id).unwrap().kept_files().len()), (ClipKind::Files, 1));
        let other = add(&mut store, &copy);
        assert_ne!(other, id);
        store.keep_files(other, &[KeptFile::new("/tmp/a.txt", vec![7; 1000])], 500).unwrap();
        store.delete_data_items(&[pick(other, file_contents::FORMAT)]).unwrap();
        assert_eq!(store.add_clip(&copy, &AddOptions::default()).unwrap(), AddOutcome::Duplicate(other));
    }
}
