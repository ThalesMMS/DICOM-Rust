use super::SuvNormalization;
use super::acquisition::{self, AcquisitionComparison, AcquisitionFacts};
use std::fmt;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceSite {
    Liver,
    BloodPool,
}
impl ReferenceSite {
    pub fn key(self) -> &'static str {
        match self {
            ReferenceSite::Liver => "liver",
            ReferenceSite::BloodPool => "blood-pool",
        }
    }
    pub fn from_key(key: &str) -> Option<ReferenceSite> {
        match key {
            "liver" => Some(ReferenceSite::Liver),
            "blood-pool" => Some(ReferenceSite::BloodPool),
            _ => None,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PercistCriteria {
    pub version: &'static str,
    pub liver_diameter_mm: f64,
    pub liver_diameter_tolerance_mm: f64,
    pub liver_factor: f64,
    pub blood_pool_factor: f64,
    pub blood_pool_diameter_mm: f64,
    pub blood_pool_length_mm: f64,
    pub blood_pool_tolerance_mm: f64,
    pub sd_factor: f64,
    pub response_percent: f64,
    pub response_absolute: f64,
    pub progression_percent: f64,
    pub progression_absolute: f64,
    pub uptake_minutes: (f64, f64),
    pub uptake_difference_minutes: f64,
    pub reference_change_percent: f64,
    pub reference_change_absolute: f64,
    pub glucose_max_mg_dl: f64,
    pub max_targets: usize,
    pub max_targets_per_organ: usize,
}
pub const PERCIST_1_0: PercistCriteria = PercistCriteria {
    version: "PERCIST 1.0",
    liver_diameter_mm: 30.0,
    liver_diameter_tolerance_mm: 1.0,
    liver_factor: 1.5,
    blood_pool_factor: 2.0,
    blood_pool_diameter_mm: 10.0,
    blood_pool_length_mm: 20.0,
    blood_pool_tolerance_mm: 1.0,
    sd_factor: 2.0,
    response_percent: 30.0,
    response_absolute: 0.8,
    progression_percent: 30.0,
    progression_absolute: 0.8,
    uptake_minutes: (50.0, 70.0),
    uptake_difference_minutes: 15.0,
    reference_change_percent: 20.0,
    reference_change_absolute: 0.3,
    glucose_max_mg_dl: 200.0,
    max_targets: 5,
    max_targets_per_organ: 2,
};
impl PercistCriteria {
    pub fn of_version(version: &str) -> Option<PercistCriteria> {
        (version == PERCIST_1_0.version).then_some(PERCIST_1_0)
    }
    pub fn measurable_threshold(&self, reference: &Reference) -> f64 {
        let factor = match reference.site {
            ReferenceSite::Liver => self.liver_factor,
            ReferenceSite::BloodPool => self.blood_pool_factor,
        };
        factor * reference.mean + self.sd_factor * reference.sd
    }
    pub fn parameters(&self) -> Vec<(&'static str, String)> {
        let n = |v: f64| crate::numtext::format_float(v, 'g', -1);
        vec![
            ("criteria", self.version.to_string()),
            ("quantity", "SULpeak (SUV normalized to lean body mass, 1 cm³ sphere)".into()),
            (
                "target lesions",
                format!(
                    "up to {}, at most {} per organ; the hottest is compared, the sum is reported",
                    self.max_targets, self.max_targets_per_organ
                ),
            ),
            (
                "liver reference",
                format!(
                    "sphere of {} mm (± {} mm) in normal liver",
                    n(self.liver_diameter_mm),
                    n(self.liver_diameter_tolerance_mm)
                ),
            ),
            (
                "blood-pool reference",
                format!(
                    "cylinder of {} mm diameter and {} mm length (± {} mm) in the descending thoracic aorta, when the liver is abnormal",
                    n(self.blood_pool_diameter_mm),
                    n(self.blood_pool_length_mm),
                    n(self.blood_pool_tolerance_mm)
                ),
            ),
            (
                "measurable lesion",
                format!(
                    "SULpeak ≥ {} × liver mean + {} × SD ({} × blood pool mean + {} × SD)",
                    n(self.liver_factor),
                    n(self.sd_factor),
                    n(self.blood_pool_factor),
                    n(self.sd_factor)
                ),
            ),
            (
                "partial metabolic response",
                format!(
                    "SULpeak falls by ≥ {} % and ≥ {} SUL",
                    n(self.response_percent),
                    n(self.response_absolute)
                ),
            ),
            (
                "progressive metabolic disease",
                format!(
                    "SULpeak rises by > {} % and > {} SUL, or new lesions, or unequivocal progression of non-target lesions",
                    n(self.progression_percent),
                    n(self.progression_absolute)
                ),
            ),
            (
                "complete metabolic response",
                "target uptake at or below the liver mean and at blood-pool background, no new lesions (confirmed by the reader)".into(),
            ),
            (
                "uptake time",
                format!(
                    "{}-{} min, exams within {} min of each other",
                    n(self.uptake_minutes.0),
                    n(self.uptake_minutes.1),
                    n(self.uptake_difference_minutes)
                ),
            ),
            (
                "reference stability",
                format!(
                    "reference mean changes by ≤ {} % and < {} SUL",
                    n(self.reference_change_percent),
                    n(self.reference_change_absolute)
                ),
            ),
            (
                "blood glucose",
                format!("≤ {} mg/dL in both exams", n(self.glucose_max_mg_dl)),
            ),
            (
                "tracer",
                "a different radionuclide or coded radiopharmaceutical in the files makes the exams not comparable".into(),
            ),
        ]
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reference {
    pub site: ReferenceSite,
    pub mean: f64,
    pub sd: f64,
    pub diameter_mm: f64,
    pub length_mm: f64,
}
#[derive(Debug, Clone, PartialEq)]
pub struct TargetLesion {
    pub label: String,
    pub sul_peak: f64,
    pub organ: String,
}
#[derive(Debug, Clone, PartialEq)]
pub struct ExamInput {
    pub normalization: SuvNormalization,
    pub reference: Option<Reference>,
    pub uptake_minutes: Option<f64>,
    pub glucose_mg_dl: Option<f64>,
    pub lesions: Vec<TargetLesion>,
    pub acquisition: Option<AcquisitionFacts>,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Answer {
    #[default]
    NotReviewed,
    Yes,
    No,
}
impl Answer {
    pub fn key(self) -> &'static str {
        match self {
            Answer::NotReviewed => "not-reviewed",
            Answer::Yes => "yes",
            Answer::No => "no",
        }
    }
    pub fn from_key(key: &str) -> Answer {
        match key {
            "yes" => Answer::Yes,
            "no" => Answer::No,
            _ => Answer::NotReviewed,
        }
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ReaderAnswers {
    pub new_lesions: Answer,
    pub non_target_progression: Answer,
    pub acquisition_comparable: Answer,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    CompleteMetabolicResponse,
    PartialMetabolicResponse,
    StableMetabolicDisease,
    ProgressiveMetabolicDisease,
}
impl Category {
    pub const ALL: [Category; 4] = [
        Category::CompleteMetabolicResponse,
        Category::PartialMetabolicResponse,
        Category::StableMetabolicDisease,
        Category::ProgressiveMetabolicDisease,
    ];
    pub fn key(self) -> &'static str {
        match self {
            Category::CompleteMetabolicResponse => "CMR",
            Category::PartialMetabolicResponse => "PMR",
            Category::StableMetabolicDisease => "SMD",
            Category::ProgressiveMetabolicDisease => "PMD",
        }
    }
    pub fn from_key(key: &str) -> Option<Category> {
        Category::ALL.into_iter().find(|c| c.key() == key)
    }
    pub fn name(self) -> &'static str {
        match self {
            Category::CompleteMetabolicResponse => "Complete metabolic response",
            Category::PartialMetabolicResponse => "Partial metabolic response",
            Category::StableMetabolicDisease => "Stable metabolic disease",
            Category::ProgressiveMetabolicDisease => "Progressive metabolic disease",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exam {
    Baseline,
    FollowUp,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Missing {
    NotLeanBodyMass(Exam, SuvNormalization),
    NoReference(Exam),
    NoBaselineLesion,
    NotMeasurable { peak: f64, threshold: f64 },
}
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Normalization(SuvNormalization, SuvNormalization),
    UptakeUnknown(Exam),
    UptakeOutside(Exam, f64),
    UptakeDifference(f64, f64),
    ReferenceSize(Exam, f64),
    BloodPoolSize(Exam, f64, f64),
    ReferenceSites,
    ReferenceChanged { before: f64, after: f64 },
    GlucoseUnknown(Exam),
    GlucoseHigh(Exam, f64),
    AcquisitionNotConfirmed,
    AcquisitionDifferent,
    TracerDifferent(String, String),
}
#[derive(Debug, Clone, PartialEq)]
pub enum Requirement {
    NewLesionsNotReviewed,
    NonTargetNotReviewed,
    FollowUpNotMeasured,
    CompleteResponseToConfirm,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Classified(Category),
    ReviewRequired {
        proposed: Option<Category>,
        requirements: Vec<Requirement>,
    },
    NotComparable(Vec<Condition>),
    Insufficient(Vec<Missing>),
}
impl Outcome {
    pub fn key(&self) -> &'static str {
        match self {
            Outcome::Classified(_) => "classified",
            Outcome::ReviewRequired { .. } => "review-required",
            Outcome::NotComparable(_) => "not-comparable",
            Outcome::Insufficient(_) => "insufficient",
        }
    }
    pub fn category(&self) -> Option<Category> {
        match self {
            Outcome::Classified(c) => Some(*c),
            _ => None,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    NewLesions,
    NonTargetProgression,
    Prerequisites,
    Comparability,
    SulRise,
    SulFall,
    SulWithin,
    AtReference,
    NotMeasured,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Assessment {
    pub version: &'static str,
    pub outcome: Outcome,
    pub decision: Decision,
    pub baseline_threshold: Option<f64>,
    pub baseline_target: Option<TargetLesion>,
    pub follow_up_target: Option<TargetLesion>,
    pub change_percent: Option<f64>,
    pub change_absolute: Option<f64>,
    pub conditions: Vec<Condition>,
    pub baseline_targets: Vec<TargetLesion>,
    pub follow_up_targets: Vec<TargetLesion>,
    pub acquisition: Option<AcquisitionComparison>,
}
impl Assessment {
    pub fn baseline_sum(&self) -> Option<f64> {
        sum(&self.baseline_targets)
    }
    pub fn follow_up_sum(&self) -> Option<f64> {
        sum(&self.follow_up_targets)
    }
    pub fn sum_change_percent(&self) -> Option<f64> {
        let (b, f) = (self.baseline_sum()?, self.follow_up_sum()?);
        (b > 0.0).then(|| (f - b) / b * 100.0)
    }
    pub fn organ_missing(&self) -> bool {
        self.baseline_targets
            .iter()
            .chain(&self.follow_up_targets)
            .any(|t| organ_key(&t.organ).is_empty())
    }
}
fn sum(targets: &[TargetLesion]) -> Option<f64> {
    (!targets.is_empty()).then(|| targets.iter().map(|t| t.sul_peak).sum())
}
pub fn organ_key(organ: &str) -> String {
    organ
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_uppercase)
        .collect()
}
pub fn select_targets(
    criteria: &PercistCriteria,
    lesions: &[TargetLesion],
    threshold: Option<f64>,
) -> Vec<TargetLesion> {
    let mut sorted: Vec<&TargetLesion> = lesions
        .iter()
        .filter(|l| l.sul_peak.is_finite())
        .filter(|l| threshold.is_none_or(|t| l.sul_peak >= t))
        .collect();
    sorted.sort_by(|a, b| b.sul_peak.total_cmp(&a.sul_peak));
    let mut out: Vec<TargetLesion> = Vec::new();
    for l in sorted {
        if out.len() >= criteria.max_targets {
            break;
        }
        let key = organ_key(&l.organ);
        let same = out.iter().filter(|t| organ_key(&t.organ) == key).count();
        if key.is_empty() || same < criteria.max_targets_per_organ {
            out.push(l.clone());
        }
    }
    out
}
impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.name(), self.key())
    }
}
fn hottest(lesions: &[TargetLesion]) -> Option<TargetLesion> {
    lesions
        .iter()
        .filter(|l| l.sul_peak.is_finite())
        .max_by(|a, b| a.sul_peak.total_cmp(&b.sul_peak))
        .cloned()
}
fn is_lbm(n: SuvNormalization) -> bool {
    matches!(
        n,
        SuvNormalization::LeanBodyMassJanmahasatian | SuvNormalization::LeanBodyMassJames128
    )
}
fn conditions(
    c: &PercistCriteria,
    baseline: &ExamInput,
    follow_up: &ExamInput,
    answers: &ReaderAnswers,
) -> Vec<Condition> {
    let mut out = Vec::new();
    if let Err(e) = baseline
        .normalization
        .comparable_with(follow_up.normalization)
    {
        out.push(Condition::Normalization(e.first, e.second));
    }
    let exams = [(Exam::Baseline, baseline), (Exam::FollowUp, follow_up)];
    for (exam, input) in exams {
        match input.uptake_minutes.filter(|m| m.is_finite()) {
            None => out.push(Condition::UptakeUnknown(exam)),
            Some(m) if m < c.uptake_minutes.0 || m > c.uptake_minutes.1 => {
                out.push(Condition::UptakeOutside(exam, m));
            }
            Some(_) => {}
        }
    }
    if let (Some(a), Some(b)) = (baseline.uptake_minutes, follow_up.uptake_minutes)
        && (a - b).abs() > c.uptake_difference_minutes
    {
        out.push(Condition::UptakeDifference(a, b));
    }
    for (exam, input) in exams {
        if let Some(r) = input.reference
            && r.site == ReferenceSite::Liver
            && (r.diameter_mm - c.liver_diameter_mm).abs() > c.liver_diameter_tolerance_mm
        {
            out.push(Condition::ReferenceSize(exam, r.diameter_mm));
        }
        if let Some(r) = input.reference
            && r.site == ReferenceSite::BloodPool
            && ((r.diameter_mm - c.blood_pool_diameter_mm).abs() > c.blood_pool_tolerance_mm
                || (r.length_mm - c.blood_pool_length_mm).abs() > c.blood_pool_tolerance_mm)
        {
            out.push(Condition::BloodPoolSize(exam, r.diameter_mm, r.length_mm));
        }
    }
    if let (Some(a), Some(b)) = (baseline.reference, follow_up.reference) {
        if a.site != b.site {
            out.push(Condition::ReferenceSites);
        } else {
            let change = (b.mean - a.mean).abs();
            let percent = if a.mean > 0.0 {
                change / a.mean * 100.0
            } else {
                f64::INFINITY
            };
            if percent > c.reference_change_percent || change >= c.reference_change_absolute {
                out.push(Condition::ReferenceChanged {
                    before: a.mean,
                    after: b.mean,
                });
            }
        }
    }
    for (exam, input) in exams {
        match input.glucose_mg_dl.filter(|g| g.is_finite()) {
            None => out.push(Condition::GlucoseUnknown(exam)),
            Some(g) if g > c.glucose_max_mg_dl => out.push(Condition::GlucoseHigh(exam, g)),
            Some(_) => {}
        }
    }
    if let (Some(a), Some(b)) = (&baseline.acquisition, &follow_up.acquisition)
        && acquisition::compare(a, b).tracer_differs()
    {
        out.push(Condition::TracerDifferent(a.tracer_text(), b.tracer_text()));
    }
    match answers.acquisition_comparable {
        Answer::Yes => {}
        Answer::No => out.push(Condition::AcquisitionDifferent),
        Answer::NotReviewed => out.push(Condition::AcquisitionNotConfirmed),
    }
    out
}
pub fn assess(
    criteria: &PercistCriteria,
    baseline: &ExamInput,
    follow_up: &ExamInput,
    answers: &ReaderAnswers,
) -> Assessment {
    let baseline_target = hottest(&baseline.lesions);
    let follow_up_target = hottest(&follow_up.lesions);
    let baseline_threshold = baseline
        .reference
        .map(|r| criteria.measurable_threshold(&r));
    let baseline_targets = select_targets(criteria, &baseline.lesions, baseline_threshold);
    let follow_up_targets = select_targets(criteria, &follow_up.lesions, None);
    let compared = match (&baseline.acquisition, &follow_up.acquisition) {
        (Some(a), Some(b)) => Some(acquisition::compare(a, b)),
        _ => None,
    };
    let (change_percent, change_absolute) = match (&baseline_target, &follow_up_target) {
        (Some(b), Some(f)) => {
            let abs = f.sul_peak - b.sul_peak;
            let pct = (b.sul_peak > 0.0).then(|| abs / b.sul_peak * 100.0);
            (pct, Some(abs))
        }
        _ => (None, None),
    };
    let found = conditions(criteria, baseline, follow_up, answers);
    let mut a = Assessment {
        version: criteria.version,
        outcome: Outcome::Insufficient(Vec::new()),
        decision: Decision::Prerequisites,
        baseline_threshold,
        baseline_target: baseline_target.clone(),
        follow_up_target: follow_up_target.clone(),
        change_percent,
        change_absolute,
        conditions: found.clone(),
        baseline_targets,
        follow_up_targets,
        acquisition: compared,
    };
    let decide = |mut a: Assessment, outcome: Outcome, decision: Decision| {
        a.outcome = outcome;
        a.decision = decision;
        a
    };
    if answers.new_lesions == Answer::Yes {
        return decide(
            a,
            Outcome::Classified(Category::ProgressiveMetabolicDisease),
            Decision::NewLesions,
        );
    }
    if answers.non_target_progression == Answer::Yes {
        return decide(
            a,
            Outcome::Classified(Category::ProgressiveMetabolicDisease),
            Decision::NonTargetProgression,
        );
    }
    let mut missing = Vec::new();
    for (exam, input) in [(Exam::Baseline, baseline), (Exam::FollowUp, follow_up)] {
        if !is_lbm(input.normalization) {
            missing.push(Missing::NotLeanBodyMass(exam, input.normalization));
        }
        if input.reference.is_none() {
            missing.push(Missing::NoReference(exam));
        }
    }
    match (&baseline_target, baseline_threshold) {
        (None, _) => missing.push(Missing::NoBaselineLesion),
        (Some(t), Some(threshold)) if t.sul_peak < threshold => {
            missing.push(Missing::NotMeasurable {
                peak: t.sul_peak,
                threshold,
            });
        }
        _ => {}
    }
    if !missing.is_empty() {
        a.outcome = Outcome::Insufficient(missing);
        return a;
    }
    if !found.is_empty() {
        return decide(a, Outcome::NotComparable(found), Decision::Comparability);
    }
    let (Some(pct), Some(abs)) = (change_percent, change_absolute) else {
        return decide(
            a,
            Outcome::ReviewRequired {
                proposed: None,
                requirements: vec![Requirement::FollowUpNotMeasured],
            },
            Decision::NotMeasured,
        );
    };
    if pct > criteria.progression_percent && abs > criteria.progression_absolute {
        return decide(
            a,
            Outcome::Classified(Category::ProgressiveMetabolicDisease),
            Decision::SulRise,
        );
    }
    let at_reference = match (&follow_up_target, follow_up.reference) {
        (Some(t), Some(r)) => t.sul_peak <= r.mean,
        _ => false,
    };
    let (proposed, decision) = if at_reference {
        (Category::CompleteMetabolicResponse, Decision::AtReference)
    } else if pct <= -criteria.response_percent && -abs >= criteria.response_absolute {
        (Category::PartialMetabolicResponse, Decision::SulFall)
    } else {
        (Category::StableMetabolicDisease, Decision::SulWithin)
    };
    let mut requirements = Vec::new();
    if answers.new_lesions == Answer::NotReviewed {
        requirements.push(Requirement::NewLesionsNotReviewed);
    }
    if answers.non_target_progression == Answer::NotReviewed {
        requirements.push(Requirement::NonTargetNotReviewed);
    }
    if at_reference {
        requirements.push(Requirement::CompleteResponseToConfirm);
    }
    if requirements.is_empty() {
        decide(a, Outcome::Classified(proposed), decision)
    } else {
        decide(
            a,
            Outcome::ReviewRequired {
                proposed: Some(proposed),
                requirements,
            },
            decision,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const SUL: SuvNormalization = SuvNormalization::LeanBodyMassJanmahasatian;
    fn liver(mean: f64, sd: f64) -> Option<Reference> {
        Some(Reference {
            site: ReferenceSite::Liver,
            mean,
            sd,
            diameter_mm: 30.0,
            length_mm: 0.0,
        })
    }
    fn exam(peaks: &[f64], liver_mean: f64) -> ExamInput {
        ExamInput {
            normalization: SUL,
            reference: liver(liver_mean, 0.2),
            uptake_minutes: Some(60.0),
            glucose_mg_dl: Some(100.0),
            lesions: peaks
                .iter()
                .enumerate()
                .map(|(i, p)| TargetLesion {
                    label: format!("L{}", i + 1),
                    sul_peak: *p,
                    organ: String::new(),
                })
                .collect(),
            acquisition: None,
        }
    }
    fn reviewed() -> ReaderAnswers {
        ReaderAnswers {
            new_lesions: Answer::No,
            non_target_progression: Answer::No,
            acquisition_comparable: Answer::Yes,
        }
    }
    fn close(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-12, "{a} != {b}");
    }
    #[test]
    fn threshold_of_liver_and_blood_pool() {
        let r = liver(2.0, 0.3).unwrap();
        close(PERCIST_1_0.measurable_threshold(&r), 1.5 * 2.0 + 2.0 * 0.3);
        let b = Reference {
            site: ReferenceSite::BloodPool,
            ..r
        };
        close(PERCIST_1_0.measurable_threshold(&b), 2.0 * 2.0 + 2.0 * 0.3);
        assert_eq!(
            PercistCriteria::of_version("PERCIST 1.0"),
            Some(PERCIST_1_0)
        );
        assert_eq!(PercistCriteria::of_version("PERCIST 2"), None);
    }
    #[test]
    fn partial_response() {
        let a = assess(
            &PERCIST_1_0,
            &exam(&[10.0, 4.0], 2.0),
            &exam(&[6.0], 2.1),
            &reviewed(),
        );
        assert_eq!(
            a.outcome,
            Outcome::Classified(Category::PartialMetabolicResponse)
        );
        assert_eq!(a.decision, Decision::SulFall);
        close(a.change_percent.unwrap(), -40.0);
        close(a.change_absolute.unwrap(), -4.0);
        close(a.baseline_threshold.unwrap(), 3.4);
        assert_eq!(a.baseline_target.unwrap().label, "L1");
        assert_eq!(a.version, "PERCIST 1.0");
    }
    #[test]
    fn response_needs_both_thresholds() {
        let a = assess(
            &PERCIST_1_0,
            &exam(&[2.5], 0.5),
            &exam(&[1.75], 0.5),
            &reviewed(),
        );
        assert_eq!(
            a.outcome,
            Outcome::Classified(Category::StableMetabolicDisease)
        );
        let a = assess(
            &PERCIST_1_0,
            &exam(&[4.0], 1.0),
            &exam(&[2.8], 1.0),
            &reviewed(),
        );
        assert_eq!(
            a.outcome,
            Outcome::Classified(Category::PartialMetabolicResponse)
        );
    }
    #[test]
    fn progression_by_sul() {
        let a = assess(
            &PERCIST_1_0,
            &exam(&[5.0], 2.0),
            &exam(&[7.0], 2.0),
            &reviewed(),
        );
        assert_eq!(
            a.outcome,
            Outcome::Classified(Category::ProgressiveMetabolicDisease)
        );
        assert_eq!(a.decision, Decision::SulRise);
        let a = assess(
            &PERCIST_1_0,
            &exam(&[5.0], 2.0),
            &exam(&[6.4], 2.0),
            &reviewed(),
        );
        assert_eq!(
            a.outcome,
            Outcome::Classified(Category::StableMetabolicDisease)
        );
        let mut answers = reviewed();
        answers.new_lesions = Answer::NotReviewed;
        let a = assess(
            &PERCIST_1_0,
            &exam(&[5.0], 2.0),
            &exam(&[7.0], 2.0),
            &answers,
        );
        assert_eq!(a.decision, Decision::SulRise);
    }
    #[test]
    fn new_lesions() {
        let mut answers = reviewed();
        answers.new_lesions = Answer::Yes;
        let a = assess(
            &PERCIST_1_0,
            &exam(&[10.0], 2.0),
            &exam(&[5.0], 2.0),
            &answers,
        );
        assert_eq!(
            a.outcome,
            Outcome::Classified(Category::ProgressiveMetabolicDisease)
        );
        assert_eq!(a.decision, Decision::NewLesions);
        answers.new_lesions = Answer::NotReviewed;
        let a = assess(
            &PERCIST_1_0,
            &exam(&[10.0], 2.0),
            &exam(&[5.0], 2.0),
            &answers,
        );
        assert_eq!(
            a.outcome,
            Outcome::ReviewRequired {
                proposed: Some(Category::PartialMetabolicResponse),
                requirements: vec![Requirement::NewLesionsNotReviewed],
            }
        );
        let mut answers = reviewed();
        answers.non_target_progression = Answer::Yes;
        let a = assess(
            &PERCIST_1_0,
            &exam(&[10.0], 2.0),
            &exam(&[5.0], 2.0),
            &answers,
        );
        assert_eq!(a.decision, Decision::NonTargetProgression);
    }
    #[test]
    fn insufficient_data() {
        let mut b = exam(&[], 2.0);
        b.normalization = SuvNormalization::BodyWeight;
        let mut f = exam(&[3.0], 2.0);
        f.reference = None;
        let a = assess(&PERCIST_1_0, &b, &f, &reviewed());
        assert_eq!(
            a.outcome,
            Outcome::Insufficient(vec![
                Missing::NotLeanBodyMass(Exam::Baseline, SuvNormalization::BodyWeight),
                Missing::NoReference(Exam::FollowUp),
                Missing::NoBaselineLesion,
            ])
        );
        assert!(
            a.conditions
                .contains(&Condition::Normalization(SuvNormalization::BodyWeight, SUL))
        );
        let a = assess(
            &PERCIST_1_0,
            &exam(&[3.3], 2.0),
            &exam(&[2.0], 2.0),
            &reviewed(),
        );
        assert_eq!(
            a.outcome,
            Outcome::Insufficient(vec![Missing::NotMeasurable {
                peak: 3.3,
                threshold: 3.4
            }])
        );
    }
    #[test]
    fn not_comparable() {
        let b = exam(&[5.0], 2.0);
        let mut f = exam(&[9.0], 2.6);
        f.uptake_minutes = Some(80.0);
        f.glucose_mg_dl = None;
        let mut answers = reviewed();
        answers.acquisition_comparable = Answer::NotReviewed;
        let a = assess(&PERCIST_1_0, &b, &f, &answers);
        assert_eq!(
            a.outcome,
            Outcome::NotComparable(vec![
                Condition::UptakeOutside(Exam::FollowUp, 80.0),
                Condition::UptakeDifference(60.0, 80.0),
                Condition::ReferenceChanged {
                    before: 2.0,
                    after: 2.6
                },
                Condition::GlucoseUnknown(Exam::FollowUp),
                Condition::AcquisitionNotConfirmed,
            ])
        );
        close(a.change_percent.unwrap(), 80.0);
        let a = assess(
            &PERCIST_1_0,
            &exam(&[5.0], 2.0),
            &exam(&[5.0], 2.29),
            &reviewed(),
        );
        assert_eq!(
            a.outcome,
            Outcome::Classified(Category::StableMetabolicDisease)
        );
        let a = assess(
            &PERCIST_1_0,
            &exam(&[5.0], 2.0),
            &exam(&[5.0], 2.35),
            &reviewed(),
        );
        assert!(matches!(a.outcome, Outcome::NotComparable(_)));
        let mut f = exam(&[5.0], 2.0);
        f.reference = Some(Reference {
            diameter_mm: 20.0,
            ..f.reference.unwrap()
        });
        f.glucose_mg_dl = Some(210.0);
        let a = assess(&PERCIST_1_0, &exam(&[5.0], 2.0), &f, &reviewed());
        assert_eq!(
            a.outcome,
            Outcome::NotComparable(vec![
                Condition::ReferenceSize(Exam::FollowUp, 20.0),
                Condition::GlucoseHigh(Exam::FollowUp, 210.0),
            ])
        );
    }
    #[test]
    fn complete_response_is_confirmed_by_the_reader() {
        let a = assess(
            &PERCIST_1_0,
            &exam(&[8.0], 2.0),
            &exam(&[1.9], 2.0),
            &reviewed(),
        );
        assert_eq!(
            a.outcome,
            Outcome::ReviewRequired {
                proposed: Some(Category::CompleteMetabolicResponse),
                requirements: vec![Requirement::CompleteResponseToConfirm],
            }
        );
        let a = assess(
            &PERCIST_1_0,
            &exam(&[8.0], 2.0),
            &exam(&[], 2.0),
            &reviewed(),
        );
        assert_eq!(
            a.outcome,
            Outcome::ReviewRequired {
                proposed: None,
                requirements: vec![Requirement::FollowUpNotMeasured],
            }
        );
        assert_eq!(a.decision, Decision::NotMeasured);
    }
    #[test]
    fn keys_round_trip() {
        for c in Category::ALL {
            assert_eq!(Category::from_key(c.key()), Some(c));
        }
        for a in [Answer::NotReviewed, Answer::Yes, Answer::No] {
            assert_eq!(Answer::from_key(a.key()), a);
        }
        for s in [ReferenceSite::Liver, ReferenceSite::BloodPool] {
            assert_eq!(ReferenceSite::from_key(s.key()), Some(s));
        }
        assert!(PERCIST_1_0.parameters().len() >= 10);
    }
    fn blood_pool(mean: f64, sd: f64) -> Option<Reference> {
        Some(Reference {
            site: ReferenceSite::BloodPool,
            mean,
            sd,
            diameter_mm: 10.0,
            length_mm: 20.0,
        })
    }
    #[test]
    fn blood_pool_reference() {
        let mut b = exam(&[5.0], 0.0);
        b.reference = blood_pool(1.5, 0.1);
        let mut f = exam(&[2.0], 0.0);
        f.reference = blood_pool(1.6, 0.1);
        let a = assess(&PERCIST_1_0, &b, &f, &reviewed());
        close(a.baseline_threshold.unwrap(), 2.0 * 1.5 + 2.0 * 0.1);
        assert_eq!(
            a.outcome,
            Outcome::Classified(Category::PartialMetabolicResponse)
        );
        let mut low = exam(&[3.1], 1.5);
        low.reference = Some(Reference {
            sd: 0.1,
            ..low.reference.unwrap()
        });
        let a = assess(&PERCIST_1_0, &low, &f, &reviewed());
        assert!(a.conditions.contains(&Condition::ReferenceSites));
        low.reference = blood_pool(1.5, 0.1);
        let a = assess(&PERCIST_1_0, &low, &f, &reviewed());
        assert_eq!(
            a.outcome,
            Outcome::Insufficient(vec![Missing::NotMeasurable {
                peak: 3.1,
                threshold: 3.2
            }])
        );
        f.reference = Some(Reference {
            length_mm: 30.0,
            ..f.reference.unwrap()
        });
        let a = assess(&PERCIST_1_0, &b, &f, &reviewed());
        assert_eq!(
            a.outcome,
            Outcome::NotComparable(vec![Condition::BloodPoolSize(Exam::FollowUp, 10.0, 30.0)])
        );
        f.reference = blood_pool(1.6, 0.1);
        let f = ExamInput {
            lesions: vec![TargetLesion {
                label: "L1".into(),
                sul_peak: 1.55,
                organ: String::new(),
            }],
            ..f
        };
        let a = assess(&PERCIST_1_0, &b, &f, &reviewed());
        assert_eq!(a.decision, Decision::AtReference);
    }
    fn lesion(label: &str, peak: f64, organ: &str) -> TargetLesion {
        TargetLesion {
            label: label.into(),
            sul_peak: peak,
            organ: organ.into(),
        }
    }
    #[test]
    fn targets_per_organ_and_their_sum() {
        let lesions = vec![
            lesion("L1", 9.0, "Liver"),
            lesion("L2", 8.0, "liver"),
            lesion("L3", 7.0, " LIVER "),
            lesion("L4", 6.0, "lung"),
            lesion("L5", 5.5, ""),
            lesion("L6", 5.0, "bone"),
            lesion("L7", 4.9, "node"),
            lesion("L8", 1.0, "node"),
        ];
        let t = select_targets(&PERCIST_1_0, &lesions, Some(3.0));
        let labels: Vec<&str> = t.iter().map(|l| l.label.as_str()).collect();
        assert_eq!(labels, ["L1", "L2", "L4", "L5", "L6"]);
        let mut b = exam(&[], 2.0);
        b.lesions = lesions;
        let mut f = exam(&[], 2.0);
        f.lesions = vec![lesion("L1", 4.0, "liver"), lesion("L4", 3.0, "lung")];
        let a = assess(&PERCIST_1_0, &b, &f, &reviewed());
        close(a.baseline_sum().unwrap(), 9.0 + 8.0 + 6.0 + 5.5 + 5.0);
        close(a.follow_up_sum().unwrap(), 7.0);
        close(a.sum_change_percent().unwrap(), (7.0 - 33.5) / 33.5 * 100.0);
        assert!(a.organ_missing());
        assert_eq!(a.baseline_target.unwrap().label, "L1");
        close(a.change_percent.unwrap(), (4.0 - 9.0) / 9.0 * 100.0);
        assert_eq!(
            a.outcome,
            Outcome::Classified(Category::PartialMetabolicResponse)
        );
        let t = select_targets(&PERCIST_1_0, &[lesion("L1", 2.0, "liver")], Some(3.0));
        assert!(t.is_empty());
    }
    fn facts(name: &str, code: Option<(&str, &str)>, half_life: f64) -> AcquisitionFacts {
        AcquisitionFacts {
            radiopharmaceutical: name.into(),
            radiopharmaceutical_code: code.map(|(v, m)| acquisition::CodeItem {
                value: v.into(),
                scheme: "SCT".into(),
                meaning: m.into(),
            }),
            half_life_seconds: half_life,
            manufacturer: "Maker".into(),
            model: "Scanner 1".into(),
            reconstruction: "OSEM".into(),
            ..AcquisitionFacts::default()
        }
    }
    #[test]
    fn another_tracer_is_not_comparable() {
        let mut b = exam(&[5.0], 2.0);
        b.acquisition = Some(facts(
            "FDG",
            Some(("35321007", "Fluorodeoxyglucose F^18^")),
            6586.2,
        ));
        let mut f = exam(&[3.0], 2.0);
        f.acquisition = Some(facts("Ga-68 PSMA-11", None, 4057.7));
        let a = assess(&PERCIST_1_0, &b, &f, &reviewed());
        assert_eq!(
            a.outcome,
            Outcome::NotComparable(vec![Condition::TracerDifferent(
                "Fluorodeoxyglucose F^18^".into(),
                "Ga-68 PSMA-11".into()
            )])
        );
        assert_eq!(a.acquisition.as_ref().unwrap().proposal(), Some(false));
        f.acquisition = b.acquisition.clone();
        let a = assess(&PERCIST_1_0, &b, &f, &reviewed());
        assert_eq!(
            a.outcome,
            Outcome::Classified(Category::PartialMetabolicResponse)
        );
        assert_eq!(a.acquisition.unwrap().proposal(), Some(true));
    }
}
