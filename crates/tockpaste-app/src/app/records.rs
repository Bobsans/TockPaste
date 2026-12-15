use tockpaste_core::{Parameters, Record, StorageError};
use zeroize::Zeroizing;

use crate::locale::Message;
use crate::otp_index::OtpIndex;
use crate::qr_import::QrImport;
use crate::views::RecordFilter;

use super::TockPaste;

pub struct RecordDraft {
    pub service: String,
    pub account: String,
    pub title: String,
    pub parameters: Parameters,
    pub source: ImportSource,
    pub pending_source: Option<ImportSource>,
    pub input: Zeroizing<String>,
    pub preview: Option<Record>,
    pub qr: QrImport,
    pub edit_index: Option<usize>,
    pub advanced: bool,
}

impl RecordDraft {
    pub fn new() -> Self {
        Self {
            service: String::new(),
            account: String::new(),
            title: String::new(),
            parameters: Parameters::default(),
            source: ImportSource::Manual,
            pending_source: None,
            input: Zeroizing::default(),
            preview: None,
            qr: QrImport::default(),
            edit_index: None,
            advanced: false,
        }
    }

    pub fn edit(index: usize, record: &Record) -> Self {
        let mut draft = Self::new();
        draft.load_fields(record);
        draft.edit_index = Some(index);
        draft
    }

    pub fn load_record(&mut self, record: Record) {
        self.load_fields(&record);
        self.preview = Some(record);
    }

    fn load_fields(&mut self, record: &Record) {
        self.service = record.service().into();
        self.account = record.account().into();
        self.title = record.title().into();
        self.parameters = record.parameters();
        self.input = Zeroizing::default();
        self.advanced = true;
    }

    pub fn has_secret(&self) -> bool {
        self.edit_index.is_some() || self.preview.is_some()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ImportSource {
    Manual,
    Link,
    Qr,
}

fn import_indices(existing: &[Record], imported: &[Record]) -> Result<Vec<usize>, StorageError> {
    if imported.is_empty() {
        return Ok(Vec::new());
    }
    let mut records: Vec<_> = existing.iter().collect();
    let mut index = OtpIndex::default();
    let mut selected = Vec::new();
    for (i, record) in imported.iter().enumerate() {
        if index.should_append(&records, record)? {
            records.push(record);
            selected.push(i);
        }
    }
    Ok(selected)
}

impl TockPaste {
    pub(super) fn invalidate_record_filters(&mut self) {
        self.revealed_code = None;
        self.pending_copy = None;
        self.copied = None;
        self.record_filter = RecordFilter::default();
        if let Some(quick) = &mut self.quick {
            quick.record_filter = RecordFilter::default();
        }
    }

    fn records_changed(&mut self, selected: usize) {
        self.invalidate_record_filters();
        self.selected = selected;
    }

    pub fn save_record(&mut self, draft: &mut RecordDraft) -> Result<(), Message> {
        let vault = self.vault.as_mut().ok_or(Message::new("unlock_first"))?;
        let index = if let Some(index) = draft.edit_index {
            if index >= vault.records().len() {
                return Err(Message::new("record_unavailable"));
            }
            vault.edit_record(
                index,
                &draft.service,
                &draft.account,
                &draft.title,
                draft.parameters,
            )?;
            index
        } else {
            if let Some(record) = &mut draft.preview {
                record.update(
                    &draft.service,
                    &draft.account,
                    &draft.title,
                    draft.parameters,
                )?;
                vault.add_record(&mut draft.preview)?;
            } else {
                let record = Record::from_base32(
                    &draft.service,
                    &draft.account,
                    &draft.title,
                    &draft.input,
                    draft.parameters,
                )?;
                vault.add_record(&mut Some(record))?;
            }
            vault.records().len() - 1
        };
        self.records_changed(index);
        self.query.clear();
        self.flash = Some((Message::new("record_saved"), false));
        Ok(())
    }

    pub fn save_import(&mut self, imported: &mut Vec<Record>) -> Result<(), Message> {
        let vault = self.vault.as_mut().ok_or(Message::new("unlock_first"))?;
        let first = vault.records().len();
        let indices = import_indices(vault.records(), imported)?;
        let added = indices.len();
        let duplicates = imported.len() - added;
        if added > 0 {
            vault.append_selected(imported, &indices)?;
            self.records_changed(first);
            self.query.clear();
        }
        let message = if duplicates > 0 {
            Message::new("import_added_with_duplicates")
                .with("added", added.to_string())
                .with("duplicates", duplicates.to_string())
        } else {
            Message::new("import_added").with("added", added.to_string())
        };
        self.flash = Some((message, false));
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<(), Message> {
        let vault = self.vault.as_mut().ok_or(Message::new("unlock_first"))?;
        if index >= vault.records().len() {
            return Err(Message::new("record_unavailable"));
        }
        vault.remove_record(index)?;
        self.records_changed(index.saturating_sub(1));
        self.flash = Some((Message::new("record_deleted"), false));
        Ok(())
    }

    pub fn move_record(&mut self, from: usize, to: usize) -> Result<(), Message> {
        let vault = self.vault.as_mut().ok_or(Message::new("vault_closed"))?;
        if from >= vault.records().len() || to >= vault.records().len() {
            return Err(Message::new("record_unavailable"));
        }
        if from == to {
            self.selected = to;
            return Ok(());
        }
        vault.move_record(from, to)?;
        self.records_changed(to);
        self.close_quick();
        self.flash = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(account: &str, title: &str) -> Record {
        Record::from_base32(
            "Example",
            account,
            title,
            "JBSWY3DPEHPK3PXP",
            Parameters::default(),
        )
        .unwrap()
    }

    #[test]
    fn editing_keeps_the_secret_in_the_vault_and_failed_previews_can_retry() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("draft.tockpaste");
        let mut vault =
            tockpaste_core::Vault::create(&path, "test", directory.path().join("locks")).unwrap();
        vault
            .replace_records(vec![record("alice", "Original")])
            .unwrap();
        let mut edit = RecordDraft::edit(0, &vault.records()[0]);
        assert!(edit.has_secret() && edit.preview.is_none() && edit.input.is_empty());
        edit.title = "Renamed".into();
        let ctx = eframe::egui::Context::default();
        let mut app = TockPaste::new(
            &ctx,
            crate::preferences::Preferences {
                show_tray_icon: false,
                hotkey: String::new(),
                ..Default::default()
            },
        );
        app.vault = Some(vault);
        app.save_record(&mut edit).unwrap();
        let edited = &app.vault.as_ref().unwrap().records()[0];
        assert_eq!(edited.title(), "Renamed");
        assert!(edited.same_otp(&record("alice", "Original")));

        let mut draft = RecordDraft::new();
        draft.load_record(record("bob", "Imported"));
        let saved = std::fs::read(&path).unwrap();
        std::fs::write(&path, b"external change").unwrap();
        assert_eq!(
            app.save_record(&mut draft),
            Err(Message::new("storage_changed"))
        );
        assert!(draft.preview.as_ref().unwrap().same_otp(&record("bob", "")));
        std::fs::write(&path, saved).unwrap();
        app.save_record(&mut draft).unwrap();
        assert!(draft.preview.is_none());
        assert_eq!(app.vault.as_ref().unwrap().records().len(), 2);
    }

    #[test]
    fn duplicate_only_import_selects_nothing() {
        let existing = [record("alice", "Original")];
        assert!(import_indices(&existing, &[]).unwrap().is_empty());
        assert!(
            import_indices(&existing, &[record("alice", "Renamed")])
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn import_keeps_the_first_occurrence_in_input_order() {
        let existing = [record("alice", "Original")];
        let imported = [
            record("bob", "First"),
            record("alice", "Renamed"),
            record("bob", "Second"),
            record("carol", "Last"),
        ];
        assert_eq!(import_indices(&existing, &imported).unwrap(), [0, 3]);
    }

    #[test]
    fn import_keeps_different_secrets_and_checks_capacity_after_duplicates() {
        let original = record("alice", "first");
        let other = Record::from_base32(
            "Example",
            "alice",
            "second",
            "AAAAAAAAAAAAAAAA",
            Parameters::default(),
        )
        .unwrap();
        let imported = [original.clone(), other.clone(), original.clone()];
        assert_eq!(import_indices(&[], &imported).unwrap(), [0, 1]);
        let full = vec![original.clone(); tockpaste_core::MAX_RECORDS];
        assert!(import_indices(&full, &[original]).unwrap().is_empty());
        assert!(matches!(
            import_indices(&full, &[other]),
            Err(StorageError::TooLarge)
        ));
    }
}
