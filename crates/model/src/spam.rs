/*
 * SPDX-FileCopyrightText: 2020 Stalwart Labs <hello@stalw.art>
 *
 * SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-SEL
 */

use crate::ids::BlobHash;

#[derive(Debug, Clone, PartialEq)]
pub enum SpamModelRecord {
    Classifier(SpamClassifierModel),
    Trainer(Box<SpamTrainerModel>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SpamModelKind {
    Classifier,
    Trainer,
}

impl SpamModelKind {
    pub const ALL: [SpamModelKind; 2] = [SpamModelKind::Classifier, SpamModelKind::Trainer];

    pub const fn as_str(self) -> &'static str {
        match self {
            SpamModelKind::Classifier => "spamClassifier",
            SpamModelKind::Trainer => "spamTrainer",
        }
    }

    pub fn from_object(object: &str) -> Option<Self> {
        SpamModelKind::ALL
            .into_iter()
            .find(|kind| kind.as_str() == object)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SpamModelChange {
    Write(SpamModelRecord),
    Delete(SpamModelKind),
}

impl SpamModelChange {
    pub const fn kind(&self) -> SpamModelKind {
        match self {
            SpamModelChange::Write(record) => record.kind(),
            SpamModelChange::Delete(kind) => *kind,
        }
    }
}

impl SpamModelRecord {
    pub const fn kind(&self) -> SpamModelKind {
        match self {
            SpamModelRecord::Classifier(_) => SpamModelKind::Classifier,
            SpamModelRecord::Trainer(_) => SpamModelKind::Trainer,
        }
    }

    pub const fn as_str(&self) -> &'static str {
        self.kind().as_str()
    }

    pub fn bit_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (SpamModelRecord::Classifier(a), SpamModelRecord::Classifier(b)) => a.bit_eq(b),
            (SpamModelRecord::Trainer(a), SpamModelRecord::Trainer(b)) => a.bit_eq(b),
            _ => false,
        }
    }
}

fn f32_eq(a: f32, b: f32) -> bool {
    a.to_bits() == b.to_bits()
}

fn f64_eq(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits()
}

fn f32s_eq(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| f32_eq(*a, *b))
}

impl SpamClassifierModel {
    fn bit_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (
                SpamClassifierModel::Fh {
                    parameters,
                    bias,
                    last_trained_at,
                },
                SpamClassifierModel::Fh {
                    parameters: other_parameters,
                    bias: other_bias,
                    last_trained_at: other_trained,
                },
            ) => {
                f32s_eq(parameters, other_parameters)
                    && f32_eq(*bias, *other_bias)
                    && last_trained_at == other_trained
            }
            (
                SpamClassifierModel::Ccfh {
                    parameters,
                    indicators,
                    bias,
                    last_trained_at,
                },
                SpamClassifierModel::Ccfh {
                    parameters: other_parameters,
                    indicators: other_indicators,
                    bias: other_bias,
                    last_trained_at: other_trained,
                },
            ) => {
                f32s_eq(parameters, other_parameters)
                    && f32s_eq(indicators, other_indicators)
                    && f32_eq(*bias, *other_bias)
                    && last_trained_at == other_trained
            }
            (SpamClassifierModel::Disabled, SpamClassifierModel::Disabled) => true,
            _ => false,
        }
    }
}

impl SpamTrainerModel {
    fn bit_eq(&self, other: &Self) -> bool {
        self.optimizer.bit_eq(&other.optimizer)
            && self.spam == other.spam
            && self.ham == other.ham
            && self.last_id == other.last_id
    }
}

impl SpamOptimizer {
    fn bit_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (SpamOptimizer::Fh(a), SpamOptimizer::Fh(b)) => a.bit_eq(b),
            (
                SpamOptimizer::Ccfh {
                    weights,
                    indicators,
                },
                SpamOptimizer::Ccfh {
                    weights: other_weights,
                    indicators: other_indicators,
                },
            ) => weights.bit_eq(other_weights) && indicators.bit_eq(other_indicators),
            _ => false,
        }
    }
}

impl Ftrl {
    fn bit_eq(&self, other: &Self) -> bool {
        f64_eq(self.alpha, other.alpha)
            && f64_eq(self.beta, other.beta)
            && f64_eq(self.l1_ratio, other.l1_ratio)
            && f64_eq(self.l2_ratio, other.l2_ratio)
            && self.zn_bias.bit_eq(&other.zn_bias)
            && self.zn.len() == other.zn.len()
            && self.zn.iter().zip(&other.zn).all(|(a, b)| a.bit_eq(b))
    }
}

impl FtrlWeight {
    fn bit_eq(&self, other: &Self) -> bool {
        f32_eq(self.z, other.z) && f64_eq(self.n, other.n)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SpamClassifierModel {
    Fh {
        parameters: Vec<f32>,
        bias: f32,
        last_trained_at: u64,
    },
    Ccfh {
        parameters: Vec<f32>,
        indicators: Vec<f32>,
        bias: f32,
        last_trained_at: u64,
    },
    Disabled,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SpamTrainerModel {
    pub optimizer: SpamOptimizer,
    pub spam: SampleReservoir,
    pub ham: SampleReservoir,
    pub last_id: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SpamOptimizer {
    Fh(Ftrl),
    Ccfh { weights: Ftrl, indicators: Ftrl },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ftrl {
    pub alpha: f64,
    pub beta: f64,
    pub l1_ratio: f64,
    pub l2_ratio: f64,
    pub zn: Vec<FtrlWeight>,
    pub zn_bias: FtrlWeight,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FtrlWeight {
    pub z: f32,
    pub n: f64,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SampleReservoir {
    pub samples: Vec<TrainingSample>,
    pub total_seen: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrainingSample {
    pub blob_hash: BlobHash,
    pub account_id: u32,
}

const ABSENT: u8 = 0;
const FOUND: u8 = 1;
const UNDECODABLE: u8 = 2;

pub struct SpamModelDigest(blake3::Hasher);

impl Default for SpamModelDigest {
    fn default() -> Self {
        SpamModelDigest(blake3::Hasher::new())
    }
}

impl SpamModelDigest {
    pub fn absent(&mut self, kind: SpamModelKind) {
        self.kind(kind, ABSENT);
    }

    pub fn undecodable(&mut self, kind: SpamModelKind) {
        self.kind(kind, UNDECODABLE);
    }

    pub fn record(&mut self, record: &SpamModelRecord) {
        self.kind(record.kind(), FOUND);
        match record {
            SpamModelRecord::Classifier(model) => self.classifier(model),
            SpamModelRecord::Trainer(model) => self.trainer(model),
        }
    }

    pub fn finish(&self) -> [u8; 16] {
        let mut out = [0; 16];
        self.0.finalize_xof().fill(&mut out);
        out
    }

    fn kind(&mut self, kind: SpamModelKind, state: u8) {
        self.len(kind.as_str().len());
        self.0.update(kind.as_str().as_bytes());
        self.0.update(&[state]);
    }

    fn len(&mut self, len: usize) {
        self.0.update(&(len as u64).to_le_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.0.update(&value.to_le_bytes());
    }

    fn f32(&mut self, value: f32) {
        self.0.update(&value.to_bits().to_le_bytes());
    }

    fn f64(&mut self, value: f64) {
        self.0.update(&value.to_bits().to_le_bytes());
    }

    fn f32s(&mut self, values: &[f32]) {
        self.len(values.len());
        for value in values {
            self.f32(*value);
        }
    }

    fn classifier(&mut self, model: &SpamClassifierModel) {
        match model {
            SpamClassifierModel::Fh {
                parameters,
                bias,
                last_trained_at,
            } => {
                self.0.update(&[0]);
                self.f32s(parameters);
                self.f32(*bias);
                self.u64(*last_trained_at);
            }
            SpamClassifierModel::Ccfh {
                parameters,
                indicators,
                bias,
                last_trained_at,
            } => {
                self.0.update(&[1]);
                self.f32s(parameters);
                self.f32s(indicators);
                self.f32(*bias);
                self.u64(*last_trained_at);
            }
            SpamClassifierModel::Disabled => {
                self.0.update(&[2]);
            }
        }
    }

    fn trainer(&mut self, model: &SpamTrainerModel) {
        match &model.optimizer {
            SpamOptimizer::Fh(weights) => {
                self.0.update(&[0]);
                self.ftrl(weights);
            }
            SpamOptimizer::Ccfh {
                weights,
                indicators,
            } => {
                self.0.update(&[1]);
                self.ftrl(weights);
                self.ftrl(indicators);
            }
        }
        self.reservoir(&model.spam);
        self.reservoir(&model.ham);
        self.u64(model.last_id);
    }

    fn ftrl(&mut self, ftrl: &Ftrl) {
        for value in [ftrl.alpha, ftrl.beta, ftrl.l1_ratio, ftrl.l2_ratio] {
            self.f64(value);
        }
        self.len(ftrl.zn.len());
        for weight in ftrl.zn.iter().chain([&ftrl.zn_bias]) {
            self.f32(weight.z);
            self.f64(weight.n);
        }
    }

    fn reservoir(&mut self, reservoir: &SampleReservoir) {
        self.len(reservoir.samples.len());
        for sample in &reservoir.samples {
            self.0.update(&sample.blob_hash.0);
            self.0.update(&sample.account_id.to_le_bytes());
        }
        self.u64(reservoir.total_seen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nan_weights_compare_by_bits() {
        let model = |bias: f32| {
            SpamModelRecord::Classifier(SpamClassifierModel::Fh {
                parameters: vec![f32::NAN, 1.0],
                bias,
                last_trained_at: 7,
            })
        };
        assert!(model(f32::NAN).bit_eq(&model(f32::NAN)));
        assert!(!model(0.0).bit_eq(&model(-0.0)));
        assert!(!model(1.0).bit_eq(&model(2.0)));
    }

    // The digest follows the model's values bit for bit and tells kinds, variants and absent models apart
    #[test]
    fn digests_follow_the_values() {
        let digest = |records: &[SpamModelRecord], absent: &[SpamModelKind]| {
            let mut digest = SpamModelDigest::default();
            records.iter().for_each(|record| digest.record(record));
            absent.iter().for_each(|kind| digest.absent(*kind));
            digest.finish()
        };
        let fh = |bias: f32| {
            SpamModelRecord::Classifier(SpamClassifierModel::Fh {
                parameters: vec![f32::NAN, 1.0],
                bias,
                last_trained_at: 7,
            })
        };
        let ccfh = SpamModelRecord::Classifier(SpamClassifierModel::Ccfh {
            parameters: vec![f32::NAN, 1.0],
            indicators: Vec::new(),
            bias: 1.0,
            last_trained_at: 7,
        });
        assert_eq!(digest(&[fh(f32::NAN)], &[]), digest(&[fh(f32::NAN)], &[]));
        assert_ne!(digest(&[fh(0.0)], &[]), digest(&[fh(-0.0)], &[]));
        assert_ne!(digest(&[fh(1.0)], &[]), digest(&[ccfh], &[]));
        assert_ne!(
            digest(&[], &[SpamModelKind::Classifier]),
            digest(&[], &[SpamModelKind::Trainer])
        );
        let mut undecodable = SpamModelDigest::default();
        undecodable.undecodable(SpamModelKind::Classifier);
        assert_ne!(
            undecodable.finish(),
            digest(&[], &[SpamModelKind::Classifier])
        );
    }
}
