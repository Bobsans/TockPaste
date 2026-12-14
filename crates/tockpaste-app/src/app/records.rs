use std::borrow::Cow;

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
        draft.load_record(record.clone());
        draft.edit_index = Some(index);
        draft
    }

    pub fn load_record(&mut self, record: Record) {
        self.service = record.service().into();
        self.account = record.account().into();
        self.title = record.title().into();
        self.parameters = record.parameters();
        self.input = Zeroizing::default();
        self.preview = Some(record);
        self.advanced = true;
    }

    pub fn record(&self) -> Result<Record, tockpaste_core::RecordError> {
        if let Some(record) = &self.preview {
            let mut record = record.clone();
            record.update(&self.service, &self.account, &self.title, self.parameters)?;
            Ok(record)
        } else {
            Record::from_base32(
                &self.service,
                &self.account,
                &self.title,
                &self.input,
                self.parameters,
            )
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ImportSource {
    Manual,
    Link,
    Qr,
}

fn merge_import<'a>(
    existing: &'a [Record],
    imported: &[Record],
) -> Result<Cow<'a, [Record]>, StorageError> {
    let mut records = Cow::Borrowed(existing);
    let mut index = OtpIndex::default();
    for record in imported {
        if index.should_append(&records, record)? {
            records.to_mut().push(record.clone());
        }
    }
    Ok(records)
}

impl TockPaste {
    pub(super) fn invalidate_record_filters(&mut self) {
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

    pub fn save_record(&mut self, draft: &RecordDraft) -> Result<(), Message> {
        let record = draft.record()?;
        let vault = self.vault.as_mut().ok_or(Message::new("unlock_first"))?;
        let mut records = vault.records().to_vec();
        let index = if let Some(index) = draft.edit_index {
            *records
                .get_mut(index)
                .ok_or(Message::new("record_unavailable"))? = record;
            index
        } else {
            records.push(record);
            records.len() - 1
        };
        vault.replace_records(records)?;
        self.records_changed(index);
        self.query.clear();
        self.flash = Some((Message::new("record_saved"), false));
        Ok(())
    }

    pub fn save_import(&mut self, imported: &[Record]) -> Result<(), Message> {
        let vault = self.vault.as_mut().ok_or(Message::new("unlock_first"))?;
        let first = vault.records().len();
        let records = merge_import(vault.records(), imported)?;
        let added = records.len() - first;
        if let Cow::Owned(records) = records {
            vault.replace_records(records)?;
            self.records_changed(first);
            self.query.clear();
        }
        let duplicates = imported.len() - added;
        let message = if duplicates > 0 {
            Message::new("import_added_with_duplicates")
                .with("added", added)
                .with("duplicates", duplicates)
        } else {
            Message::new("import_added").with("added", added)
        };
        self.flash = Some((message, false));
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<(), Message> {
        let vault = self.vault.as_mut().ok_or(Message::new("unlock_first"))?;
        if index >= vault.records().len() {
            return Err(Message::new("record_unavailable"));
        }
        let mut records = vault.records().to_vec();
        records.remove(index);
        vault.replace_records(records)?;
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
        let mut records = vault.records().to_vec();
        let moved = records.remove(from);
        records.insert(to, moved);
        vault.replace_records(records)?;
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
    fn duplicate_only_import_borrows_the_original_records() {
        let existing = [record("alice", "Original")];
        assert!(matches!(merge_import(&existing, &[]), Ok(Cow::Borrowed(_))));
        let merged = merge_import(&existing, &[record("alice", "Renamed")]).unwrap();
        assert!(matches!(merged, Cow::Borrowed(_)));
        assert_eq!(merged[0].title(), "Original");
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
        let merged = merge_import(&existing, &imported).unwrap();
        let titles: Vec<_> = merged.iter().map(Record::title).collect();
        assert_eq!(titles, ["Original", "First", "Last"]);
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
        assert_eq!(merge_import(&[], &imported).unwrap().len(), 2);
        let full = vec![original.clone(); tockpaste_core::MAX_RECORDS];
        assert!(matches!(
            merge_import(&full, &[original]),
            Ok(Cow::Borrowed(_))
        ));
        assert!(matches!(
            merge_import(&full, &[other]),
            Err(StorageError::TooLarge)
        ));
    }
}
