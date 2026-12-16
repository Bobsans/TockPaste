use eframe::egui;
use std::sync::{
    Arc,
    mpsc::{Receiver, TryRecvError},
};
use tockpaste_core::{
    Parameters, PreparedRecords, Record, RecordChange, RecordSnapshot, StorageError,
};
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

    pub fn saving_records(&self) -> bool {
        self.record_save.is_some()
    }

    pub fn cancel_record_save(&mut self) {
        self.record_save = None;
    }

    fn start_record_save(
        &mut self,
        ctx: &egui::Context,
        request: SaveRequest,
    ) -> Result<(), Message> {
        if self.busy() {
            return Ok(());
        }
        let vault = self.vault.as_ref().ok_or(Message::new("unlock_first"))?;
        let snapshot = vault.record_snapshot();
        let in_dialog = !matches!(request, SaveRequest::Move { .. });
        let receiver = super::jobs::spawn_worker(ctx, egui::ViewportId::ROOT, move || {
            request.prepare(snapshot)
        })?;
        self.close_quick();
        self.dialog_error = None;
        self.record_save = Some(RecordSave {
            in_dialog,
            receiver,
        });
        ctx.request_repaint();
        Ok(())
    }

    pub(super) fn finish_record_save(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.record_save else { return };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(Message::new("job_interrupted")),
        };
        let in_dialog = job.in_dialog;
        self.record_save = None;
        if in_dialog
            && !matches!(
                self.dialog,
                Some(super::Dialog::Record(_) | super::Dialog::Remove(_))
            )
        {
            return;
        }
        let result = result.and_then(|outcome| {
            if let Some((prepared, selected)) = outcome.write {
                self.vault
                    .as_mut()
                    .ok_or(Message::new("vault_closed"))?
                    .commit_records(prepared)?;
                self.records_changed(selected);
                if outcome.clear_search {
                    self.query.clear();
                }
            }
            Ok(outcome.notice)
        });
        match result {
            Ok(notice) => {
                self.flash = notice.map(|message| (message, false));
                if in_dialog {
                    self.dialog = None;
                    self.dialog_error = None;
                    ctx.send_viewport_cmd_to(egui::ViewportId::ROOT, egui::ViewportCommand::Focus);
                }
            }
            Err(error) if in_dialog => self.dialog_error = Some(error),
            Err(error) => self.flash = Some((error, true)),
        }
        ctx.request_repaint();
    }

    pub fn save_record(&mut self, ctx: &egui::Context, draft: &RecordDraft) -> Result<(), Message> {
        let mut candidate = if let Some(index) = draft.edit_index {
            self.vault
                .as_ref()
                .and_then(|v| v.records().get(index))
                .ok_or(Message::new("record_unavailable"))?
                .clone()
        } else if let Some(preview) = &draft.preview {
            preview.clone()
        } else {
            let record = Record::from_base32(
                &draft.service,
                &draft.account,
                &draft.title,
                &draft.input,
                draft.parameters,
            )?;
            return self.start_record_save(ctx, SaveRequest::Save(None, record));
        };
        candidate.update(
            &draft.service,
            &draft.account,
            &draft.title,
            draft.parameters,
        )?;
        self.start_record_save(ctx, SaveRequest::Save(draft.edit_index, candidate))
    }

    pub fn save_import(
        &mut self,
        ctx: &egui::Context,
        imported: &Arc<Vec<Record>>,
    ) -> Result<(), Message> {
        self.start_record_save(ctx, SaveRequest::Import(Arc::clone(imported)))
    }

    pub fn remove(&mut self, ctx: &egui::Context, index: usize) -> Result<(), Message> {
        let vault = self.vault.as_ref().ok_or(Message::new("unlock_first"))?;
        if index >= vault.records().len() {
            return Err(Message::new("record_unavailable"));
        }
        self.start_record_save(ctx, SaveRequest::Remove(index))
    }

    pub fn move_record(
        &mut self,
        ctx: &egui::Context,
        from: usize,
        to: usize,
    ) -> Result<(), Message> {
        let vault = self.vault.as_ref().ok_or(Message::new("vault_closed"))?;
        if from >= vault.records().len() || to >= vault.records().len() {
            return Err(Message::new("record_unavailable"));
        }
        if from == to {
            self.selected = to;
            return Ok(());
        }
        self.start_record_save(ctx, SaveRequest::Move { from, to })
    }
}

pub(super) struct RecordSave {
    in_dialog: bool,
    receiver: Receiver<Result<SaveOutcome, Message>>,
}

struct SaveOutcome {
    write: Option<(PreparedRecords, usize)>,
    clear_search: bool,
    notice: Option<Message>,
}

enum SaveRequest {
    Save(Option<usize>, Record),
    Import(Arc<Vec<Record>>),
    Remove(usize),
    Move { from: usize, to: usize },
}

impl SaveRequest {
    fn prepare(self, snapshot: RecordSnapshot) -> Result<SaveOutcome, Message> {
        let first = snapshot.records().len();
        let (change, selected, clear_search, notice) = match self {
            Self::Save(index, record) => {
                let change = match index {
                    Some(i) => RecordChange::Replace(i, record),
                    None => RecordChange::Append(vec![record]),
                };
                (
                    change,
                    index.unwrap_or(first),
                    true,
                    Some(Message::new("record_saved")),
                )
            }
            Self::Import(imported) => {
                let indices = import_indices(snapshot.records(), &imported)?;
                let added = indices.len();
                let duplicates = imported.len() - added;
                let notice = if duplicates > 0 {
                    Message::new("import_added_with_duplicates")
                        .with("added", added.to_string())
                        .with("duplicates", duplicates.to_string())
                } else {
                    Message::new("import_added").with("added", added.to_string())
                };
                if added == 0 {
                    return Ok(SaveOutcome {
                        write: None,
                        clear_search: false,
                        notice: Some(notice),
                    });
                }
                let records = indices.into_iter().map(|i| imported[i].clone()).collect();
                (RecordChange::Append(records), first, true, Some(notice))
            }
            Self::Remove(index) => (
                RecordChange::Remove(index),
                index.saturating_sub(1),
                false,
                Some(Message::new("record_deleted")),
            ),
            Self::Move { from, to } => (RecordChange::Move { from, to }, to, false, None),
        };
        Ok(SaveOutcome {
            write: Some((snapshot.prepare(change)?, selected)),
            clear_search,
            notice,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Dialog;

    fn finish(app: &mut TockPaste, ctx: &egui::Context) {
        assert!(app.saving_records() && app.busy());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while app.busy() {
            assert!(std::time::Instant::now() < deadline);
            app.finish_job(ctx);
            std::thread::yield_now();
        }
    }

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
        app.save_record(&ctx, &edit).unwrap();
        app.dialog = Some(Dialog::Record(Box::new(edit)));
        assert_eq!(app.vault.as_ref().unwrap().records()[0].title(), "Original");
        finish(&mut app, &ctx);
        assert!(app.dialog.is_none());
        let edited = &app.vault.as_ref().unwrap().records()[0];
        assert_eq!(edited.title(), "Renamed");
        assert!(edited.same_otp(&record("alice", "Original")));

        let mut draft = RecordDraft::new();
        draft.load_record(record("bob", "Imported"));
        let saved = std::fs::read(&path).unwrap();
        std::fs::write(&path, b"external change").unwrap();
        app.save_record(&ctx, &draft).unwrap();
        app.dialog = Some(Dialog::Record(Box::new(draft)));
        finish(&mut app, &ctx);
        assert_eq!(app.dialog_error, Some(Message::new("storage_changed")));
        let Some(Dialog::Record(draft)) = app.dialog.take() else {
            panic!("missing draft")
        };
        assert!(draft.preview.as_ref().unwrap().same_otp(&record("bob", "")));
        std::fs::write(&path, saved).unwrap();
        app.save_record(&ctx, &draft).unwrap();
        app.save_record(&ctx, &draft).unwrap();
        app.dialog = Some(Dialog::Record(draft));
        finish(&mut app, &ctx);
        assert!(app.dialog.is_none() && app.dialog_error.is_none());
        assert_eq!(app.vault.as_ref().unwrap().records().len(), 2);
    }

    #[test]
    fn queued_changes_commit_once_and_lock_discards_a_pending_delete() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("batch.tockpaste");
        let locks = dir.path().join("locks");
        let ctx = egui::Context::default();
        let mut app = TockPaste::new(
            &ctx,
            crate::preferences::Preferences {
                last_file: Some(path.clone()),
                show_tray_icon: false,
                hotkey: String::new(),
                ..Default::default()
            },
        );
        app.vault = Some(tockpaste_core::Vault::create(&path, "test", locks.clone()).unwrap());
        let mut draft = RecordDraft::new();
        draft.source = ImportSource::Qr;
        draft.qr.records = Arc::new(vec![
            record("a", "A"),
            record("a", "duplicate"),
            record("b", "B"),
        ]);
        app.query = "missing".into();
        app.save_import(&ctx, &draft.qr.records).unwrap();
        app.dialog = Some(Dialog::Record(Box::new(draft)));
        finish(&mut app, &ctx);
        assert!(app.query.is_empty() && app.dialog.is_none());
        assert_eq!(app.vault.as_ref().unwrap().records().len(), 2);
        assert_eq!(app.remove(&ctx, 2), Err(Message::new("record_unavailable")));
        app.move_record(&ctx, 1, 1).unwrap();
        assert_eq!(app.selected, 1);
        assert!(!app.busy());
        app.move_record(&ctx, 0, 1).unwrap();
        finish(&mut app, &ctx);
        assert_eq!(app.selected, 1);
        assert_eq!(app.vault.as_ref().unwrap().records()[1].title(), "A");
        app.set_dialog(Dialog::Remove(1));
        app.remove(&ctx, 1).unwrap();
        finish(&mut app, &ctx);
        assert_eq!(app.selected, 0);
        let saved = std::fs::read(&path).unwrap();
        app.set_dialog(Dialog::Remove(0));
        app.remove(&ctx, 0).unwrap();
        app.lock();
        app.finish_job(&ctx);
        assert!(!app.busy() && app.vault.is_none());
        let reopened = tockpaste_core::Vault::open(&path, "test", locks).unwrap();
        assert_eq!(reopened.records().len(), 1);
        assert_eq!(reopened.records()[0].title(), "B");
        assert_eq!(std::fs::read(path).unwrap(), saved);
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
