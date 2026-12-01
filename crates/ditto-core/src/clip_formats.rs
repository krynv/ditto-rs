//! The single formats of a clip (Ditto: "Copy Formats" of its Copy Properties, `DeleteFormats` and
//! "Selected format MD5"), and changing what a clip is without changing what it is called.

use crate::i18n::mark;
use crate::model::ClipContent;
use crate::script::md5::Md5;
use crate::store::Store;
use crate::{Error, Result};

/// The MD5 of a format's bytes as Ditto shows it, in capital hexadecimal digits.
pub fn md5(data: &[u8]) -> String {
    let mut md5 = Md5::new();
    md5.update(data);
    md5.hex_upper()
}

impl Store {
    /// Change what a clip is. With `rename` it gets the description that comes with that (Ditto:
    /// "Update clip description on save?"), otherwise it keeps the one it has.
    pub fn change_clip(&mut self, id: i64, rename: bool, change: impl FnOnce(&mut Store) -> Result<()>) -> Result<()> {
        let title = self.summary(id)?.description;
        change(self)?;
        if rename { Ok(()) } else { self.set_description(id, &title) }
    }

    /// Replace what a clip is, in the same way.
    pub fn replace_content_as(&mut self, id: i64, content: &ClipContent, description_chars: usize, rename: bool) -> Result<()> {
        self.change_clip(id, rename, |store| store.replace_content(id, content, description_chars))
    }

    /// Take these formats off a clip. It keeps its description, as in Ditto. One format has to
    /// stay: Ditto leaves a clip behind that nothing can be done with.
    pub fn delete_formats(&mut self, id: i64, names: &[String]) -> Result<()> {
        let content = self.content(id)?;
        let left = content.formats().iter().filter(|format| !names.contains(&format.name)).count();
        if left == 0 {
            return Err(Error::Invalid(mark("a clip cannot be empty").into()));
        }
        let items: Vec<(i64, String)> = names.iter().map(|name| (id, name.clone())).collect();
        self.delete_data_items(&items).map(|_| ())
    }

    /// The MD5 of one format of a clip, or nothing if it does not have that.
    pub fn format_md5(&self, id: i64, name: &str) -> Result<Option<String>> {
        Ok(self.content(id)?.get(name).map(md5))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ClipKind, formats};
    use crate::store::AddOptions;

    fn with_three() -> (Store, i64) {
        let mut s = Store::open_in_memory().unwrap();
        let content = ClipContent::from_text("hello").with(formats::HTML, b"<b>hello</b>".to_vec()).with(formats::PNG, crate::model::tests::tiny_png());
        let id = s.add_clip(&content, &AddOptions::default()).unwrap().id();
        (s, id)
    }

    #[test]
    fn a_format_can_be_deleted_and_the_clip_keeps_its_name() {
        let (mut s, id) = with_three();
        s.set_description(id, "My greeting").unwrap();
        s.set_never_auto_delete(id, true).unwrap();
        let before = s.summary(id).unwrap();
        s.delete_formats(id, &["html".into()]).unwrap();
        let after = s.summary(id).unwrap();
        assert_eq!(after.formats, ["png", "text"]);
        assert_eq!((after.description.as_str(), after.kind, after.never_auto_delete), ("My greeting", ClipKind::Text, true));
        assert_eq!(after.size_bytes, before.size_bytes - 12);
        assert_eq!((after.created_at, after.last_used_at), (before.created_at, before.last_used_at));
        assert_eq!(s.content(id).unwrap().html(), None);

        // Without its text it is a picture, and it is found as the copy of one.
        s.delete_formats(id, &["text".into()]).unwrap();
        let picture = s.summary(id).unwrap();
        assert_eq!((picture.kind, picture.has_thumbnail, picture.description.as_str()), (ClipKind::Image, true, "My greeting"));
        assert_eq!(s.next_image_to_read(&[]).unwrap().map(|i| i.id), Some(id));
        let again = s.add_clip(&ClipContent::from_png(crate::model::tests::tiny_png()), &AddOptions::default()).unwrap();
        assert_eq!(again.id(), id, "a copy of the same is this clip");
    }

    #[test]
    fn several_go_at_once_and_one_stays() {
        let (mut s, id) = with_three();
        s.delete_formats(id, &["html".into(), "png".into()]).unwrap();
        let summary = s.summary(id).unwrap();
        assert_eq!((summary.formats, summary.has_thumbnail), (vec!["text".to_string()], false));
        for names in [vec!["text".to_string()], vec!["text".into(), "html".into()]] {
            assert_eq!(s.delete_formats(id, &names).unwrap_err().to_string(), "a clip cannot be empty");
        }
        assert_eq!(s.content(id).unwrap().text(), Some("hello"));
        // What it does not have changes nothing.
        s.delete_formats(id, &["rtf".into()]).unwrap();
        s.delete_formats(id, &[]).unwrap();
        assert_eq!(s.summary(id).unwrap().formats, ["text"]);
        assert!(matches!(s.delete_formats(999, &["text".into()]), Err(Error::NotFound(_))));
    }

    #[test]
    fn the_md5_is_that_of_the_bytes() {
        let (s, id) = with_three();
        assert_eq!(s.format_md5(id, "text").unwrap().as_deref(), Some("5D41402ABC4B2A76B9719D911017C592"));
        assert_eq!(s.format_md5(id, "html").unwrap(), Some(md5(b"<b>hello</b>")));
        assert_eq!(s.format_md5(id, "rtf").unwrap(), None);
        assert!(s.format_md5(999, "text").is_err());
        assert_eq!(md5(b""), "D41D8CD98F00B204E9800998ECF8427E");
    }

    #[test]
    fn a_clip_is_renamed_only_if_that_is_wanted() {
        let (mut s, id) = with_three();
        s.set_description(id, "My greeting").unwrap();
        s.replace_content_as(id, &ClipContent::from_text("goodbye"), 500, false).unwrap();
        assert_eq!((s.summary(id).unwrap().description.as_str(), s.content(id).unwrap().text()), ("My greeting", Some("goodbye")));
        s.replace_content_as(id, &ClipContent::from_text("goodbye again"), 7, true).unwrap();
        assert_eq!(s.summary(id).unwrap().description, "goodbye");
        assert!(s.replace_content_as(999, &ClipContent::from_text("x"), 7, true).is_err());
        s.change_clip(id, false, |s| s.update_text(id, "farewell", 500)).unwrap();
        assert_eq!((s.summary(id).unwrap().description.as_str(), s.content(id).unwrap().text()), ("goodbye", Some("farewell")));
        // What cannot be done leaves it as it was.
        assert!(s.change_clip(id, false, |s| s.update_text(id, "", 500)).is_err());
        assert_eq!(s.summary(id).unwrap().description, "goodbye");
    }
}
