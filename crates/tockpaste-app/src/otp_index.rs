use std::borrow::Borrow;
use std::collections::HashMap;
use std::hash::BuildHasher;
use tockpaste_core::{MAX_RECORDS, Record, StorageError};

/// An append-only index for one import. Keep only positions and randomized
/// hashes of public fields. The record itself decides equality, including secrets.
#[derive(Default)]
pub(crate) struct OtpIndex {
    buckets: HashMap<u64, Vec<usize>>,
    indexed: usize,
}

impl OtpIndex {
    fn key(&self, record: &Record) -> u64 {
        let params = record.parameters();
        self.buckets.hasher().hash_one((
            record.service(),
            record.account(),
            params.algorithm.label(),
            params.digits,
            params.period,
        ))
    }

    pub fn should_append(
        &mut self,
        records: &[impl Borrow<Record>],
        candidate: &Record,
    ) -> Result<bool, StorageError> {
        for (offset, record) in records[self.indexed..].iter().enumerate() {
            let key = self.key(record.borrow());
            self.buckets
                .entry(key)
                .or_default()
                .push(self.indexed + offset);
        }
        self.indexed = records.len();
        if self
            .buckets
            .get(&self.key(candidate))
            .is_some_and(|indices| {
                indices
                    .iter()
                    .any(|&i| records[i].borrow().same_otp(candidate))
            })
        {
            return Ok(false);
        }
        if records.len() >= MAX_RECORDS {
            return Err(StorageError::TooLarge);
        }
        Ok(true)
    }
}
