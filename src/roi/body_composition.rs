#![allow(clippy::neg_cmp_op_on_partial_ord)]
use super::Error;
pub const ERR_BODY_COMPOSITION_INPUT: &str = "roi: invalid body composition input";
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HuRange {
    pub min: f64,
    pub max: f64,
}
impl HuRange {
    pub fn contains(&self, hu: f64) -> bool {
        hu >= self.min && hu <= self.max
    }
}
pub const SKELETAL_MUSCLE_HU: HuRange = HuRange {
    min: -29.0,
    max: 150.0,
};
pub const ADIPOSE_HU: HuRange = HuRange {
    min: -190.0,
    max: -30.0,
};
pub const REGION_NONE: u8 = 0;
pub const REGION_SUBCUTANEOUS: u8 = 1;
pub const REGION_MUSCLE: u8 = 2;
pub const REGION_VISCERAL: u8 = 3;
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Compartments {
    pub skeletal_muscle_cm2: f64,
    pub skeletal_muscle_pixels: i64,
    pub skeletal_muscle_mean_hu: Option<f64>,
    pub intermuscular_fat_cm2: f64,
    pub visceral_fat_cm2: f64,
    pub subcutaneous_fat_cm2: f64,
}
pub fn compartments(
    values: &[f32],
    regions: &[u8],
    pixel_area_mm2: f64,
) -> Result<Compartments, Error> {
    if values.len() != regions.len() || values.is_empty() {
        return Err(Error::wrap(
            ERR_BODY_COMPOSITION_INPUT,
            "the values and the regions differ in size",
        ));
    }
    if !(pixel_area_mm2 > 0.0) || !pixel_area_mm2.is_finite() {
        return Err(Error::wrap(
            ERR_BODY_COMPOSITION_INPUT,
            "the pixel area must be positive",
        ));
    }
    let (mut muscle, mut imat, mut vat, mut sat) = (0i64, 0i64, 0i64, 0i64);
    let mut muscle_sum = 0.0f64;
    for (&value, &region) in values.iter().zip(regions) {
        let hu = f64::from(value);
        if !hu.is_finite() {
            continue;
        }
        match region {
            REGION_MUSCLE if SKELETAL_MUSCLE_HU.contains(hu) => {
                muscle += 1;
                muscle_sum += hu;
            }
            REGION_MUSCLE if ADIPOSE_HU.contains(hu) => imat += 1,
            REGION_VISCERAL if ADIPOSE_HU.contains(hu) => vat += 1,
            REGION_SUBCUTANEOUS if ADIPOSE_HU.contains(hu) => sat += 1,
            _ => {}
        }
    }
    let cm2 = |pixels: i64| pixels as f64 * pixel_area_mm2 / 100.0;
    Ok(Compartments {
        skeletal_muscle_cm2: cm2(muscle),
        skeletal_muscle_pixels: muscle,
        skeletal_muscle_mean_hu: (muscle > 0).then(|| muscle_sum / muscle as f64),
        intermuscular_fat_cm2: cm2(imat),
        visceral_fat_cm2: cm2(vat),
        subcutaneous_fat_cm2: cm2(sat),
    })
}
fn positive(value: f64) -> bool {
    value.is_finite() && value > 0.0
}
pub fn skeletal_muscle_index(skeletal_muscle_cm2: f64, height_m: f64) -> Option<f64> {
    (positive(height_m) && skeletal_muscle_cm2.is_finite() && skeletal_muscle_cm2 >= 0.0)
        .then(|| skeletal_muscle_cm2 / (height_m * height_m))
}
pub fn body_mass_index(weight_kg: f64, height_m: f64) -> Option<f64> {
    (positive(weight_kg) && positive(height_m)).then(|| weight_kg / (height_m * height_m))
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sex {
    Male,
    Female,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReferenceQuantity {
    SkeletalMuscleIndex,
    MuscleAttenuation,
    LiverAttenuation,
    LiverMinusSpleen,
    LiverSpleenRatio,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReferenceSource {
    Prado2008,
    Martin2013,
    Pickhardt2012,
    Park2006,
}
impl ReferenceSource {
    pub fn citation(self) -> &'static str {
        match self {
            ReferenceSource::Prado2008 => "Prado et al., Lancet Oncol 2008",
            ReferenceSource::Martin2013 => "Martin et al., J Clin Oncol 2013",
            ReferenceSource::Pickhardt2012 => "Pickhardt et al., Eur Radiol 2012",
            ReferenceSource::Park2006 => "Park et al., Radiology 2006",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reference {
    pub source: ReferenceSource,
    pub quantity: ReferenceQuantity,
    pub threshold: f64,
    pub inclusive: bool,
    pub value: f64,
    pub below: bool,
}
fn reference(
    source: ReferenceSource,
    quantity: ReferenceQuantity,
    threshold: f64,
    inclusive: bool,
    value: f64,
) -> Reference {
    Reference {
        source,
        quantity,
        threshold,
        inclusive,
        value,
        below: if inclusive {
            value <= threshold
        } else {
            value < threshold
        },
    }
}
pub fn muscle_references(
    sex: Option<Sex>,
    body_mass_index: Option<f64>,
    skeletal_muscle_index: Option<f64>,
    muscle_mean_hu: Option<f64>,
) -> Vec<Reference> {
    use ReferenceQuantity::{MuscleAttenuation, SkeletalMuscleIndex};
    use ReferenceSource::{Martin2013, Prado2008};
    let mut out = Vec::new();
    if let (Some(sex), Some(smi)) = (sex, skeletal_muscle_index) {
        let prado = match sex {
            Sex::Male => 52.4,
            Sex::Female => 38.5,
        };
        out.push(reference(Prado2008, SkeletalMuscleIndex, prado, true, smi));
        let martin = match (sex, body_mass_index) {
            (Sex::Female, _) => Some(41.0),
            (Sex::Male, Some(bmi)) if bmi < 25.0 => Some(43.0),
            (Sex::Male, Some(_)) => Some(53.0),
            (Sex::Male, None) => None,
        };
        if let Some(martin) = martin {
            out.push(reference(
                Martin2013,
                SkeletalMuscleIndex,
                martin,
                false,
                smi,
            ));
        }
    }
    if let (Some(bmi), Some(hu)) = (body_mass_index, muscle_mean_hu) {
        let threshold = if bmi < 25.0 { 41.0 } else { 33.0 };
        out.push(reference(
            Martin2013,
            MuscleAttenuation,
            threshold,
            false,
            hu,
        ));
    }
    out
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiverSpleen {
    pub liver_hu: f64,
    pub spleen_hu: Option<f64>,
    pub difference_hu: Option<f64>,
    pub ratio: Option<f64>,
}
pub fn liver_spleen(liver_hu: f64, spleen_hu: Option<f64>) -> Option<LiverSpleen> {
    if !liver_hu.is_finite() {
        return None;
    }
    let spleen_hu = spleen_hu.filter(|s| s.is_finite());
    Some(LiverSpleen {
        liver_hu,
        spleen_hu,
        difference_hu: spleen_hu.map(|s| liver_hu - s),
        ratio: spleen_hu.filter(|&s| s > 0.0).map(|s| liver_hu / s),
    })
}
pub fn steatosis_references(measured: &LiverSpleen) -> Vec<Reference> {
    use ReferenceQuantity::{LiverAttenuation, LiverMinusSpleen, LiverSpleenRatio};
    use ReferenceSource::{Park2006, Pickhardt2012};
    let mut out = vec![reference(
        Pickhardt2012,
        LiverAttenuation,
        48.0,
        true,
        measured.liver_hu,
    )];
    if let Some(difference) = measured.difference_hu {
        out.push(reference(
            Park2006,
            LiverMinusSpleen,
            -9.0,
            true,
            difference,
        ));
    }
    if let Some(ratio) = measured.ratio {
        out.push(reference(Park2006, LiverSpleenRatio, 0.8, true, ratio));
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    fn phantom() -> (Vec<f32>, Vec<u8>) {
        let mut values = vec![0f32; 10_000];
        let mut regions = vec![REGION_NONE; 10_000];
        for i in 0..10_000 {
            let row = i / 100;
            let (region, hu) = match row {
                0..10 => (REGION_SUBCUTANEOUS, if i < 50 { 30.0 } else { -100.0 }),
                10..40 => {
                    let k = i - 1_000;
                    (
                        REGION_MUSCLE,
                        if k < 2_500 {
                            45.0
                        } else if k < 2_800 {
                            -80.0
                        } else {
                            400.0
                        },
                    )
                }
                40..90 => (
                    REGION_VISCERAL,
                    if i - 4_000 < 2_000 { -95.0 } else { 55.0 },
                ),
                _ => (REGION_NONE, -100.0),
            };
            values[i] = hu;
            regions[i] = region;
        }
        (values, regions)
    }
    #[test]
    fn the_phantom_areas_are_its_pixel_counts() {
        let (values, regions) = phantom();
        let c = compartments(&values, &regions, 0.64).unwrap();
        assert_eq!(c.skeletal_muscle_pixels, 2_500);
        assert!((c.skeletal_muscle_cm2 - 16.0).abs() < 1e-9);
        assert!((c.skeletal_muscle_mean_hu.unwrap() - 45.0).abs() < 1e-9);
        assert!((c.intermuscular_fat_cm2 - 1.92).abs() < 1e-9);
        assert!((c.visceral_fat_cm2 - 12.8).abs() < 1e-9);
        assert!((c.subcutaneous_fat_cm2 - 950.0 * 0.64 / 100.0).abs() < 1e-9);
    }
    #[test]
    fn the_range_limits_are_counted() {
        let values = [-29.0f32, 150.0, -30.0, -190.0, -191.0, 151.0, f32::NAN];
        let regions = [REGION_MUSCLE; 7];
        let c = compartments(&values, &regions, 100.0).unwrap();
        assert_eq!(c.skeletal_muscle_pixels, 2);
        assert!((c.intermuscular_fat_cm2 - 2.0).abs() < 1e-12);
        assert!(compartments(&values, &regions[..3], 1.0).is_err());
        assert!(compartments(&values, &regions, 0.0).is_err());
        assert!(compartments(&[], &[], 1.0).is_err());
    }
    #[test]
    fn indices_divide_by_the_square_of_the_height() {
        let smi = skeletal_muscle_index(150.0, 1.75).unwrap();
        assert!((smi - 150.0 / 3.0625).abs() < 1e-12);
        let bmi = body_mass_index(80.0, 1.75).unwrap();
        assert!((bmi - 80.0 / 3.0625).abs() < 1e-12);
        assert_eq!(skeletal_muscle_index(150.0, 0.0), None);
        assert_eq!(body_mass_index(0.0, 1.75), None);
        assert_eq!(body_mass_index(80.0, f64::NAN), None);
    }
    #[test]
    fn muscle_references_follow_sex_and_body_mass_index() {
        let refs = muscle_references(Some(Sex::Male), Some(26.1), Some(48.98), Some(30.0));
        assert_eq!(refs.len(), 3);
        assert_eq!(
            (refs[0].source, refs[0].threshold, refs[0].below),
            (ReferenceSource::Prado2008, 52.4, true)
        );
        assert_eq!(
            (refs[1].source, refs[1].threshold, refs[1].below),
            (ReferenceSource::Martin2013, 53.0, true)
        );
        assert_eq!(
            (refs[2].quantity, refs[2].threshold, refs[2].below),
            (ReferenceQuantity::MuscleAttenuation, 33.0, true)
        );
        let refs = muscle_references(Some(Sex::Male), Some(22.0), Some(48.98), Some(42.0));
        assert_eq!((refs[1].threshold, refs[1].below), (43.0, false));
        assert_eq!((refs[2].threshold, refs[2].below), (41.0, false));
        let refs = muscle_references(Some(Sex::Female), None, Some(38.5), None);
        assert_eq!(refs.len(), 2);
        assert_eq!((refs[0].threshold, refs[0].below), (38.5, true));
        assert_eq!((refs[1].threshold, refs[1].below), (41.0, true));
        assert!(muscle_references(None, None, Some(40.0), Some(30.0)).is_empty());
        assert_eq!(
            muscle_references(Some(Sex::Male), None, Some(40.0), Some(30.0)).len(),
            1
        );
    }
    #[test]
    fn liver_and_spleen_give_difference_and_ratio() {
        let m = liver_spleen(38.0, Some(50.0)).unwrap();
        assert_eq!(m.difference_hu, Some(-12.0));
        assert!((m.ratio.unwrap() - 0.76).abs() < 1e-12);
        let refs = steatosis_references(&m);
        assert_eq!(refs.len(), 3);
        assert!(refs.iter().all(|r| r.below));
        let m = liver_spleen(60.0, Some(50.0)).unwrap();
        assert!(steatosis_references(&m).iter().all(|r| !r.below));
        let m = liver_spleen(48.0, None).unwrap();
        let refs = steatosis_references(&m);
        assert_eq!(refs.len(), 1);
        assert!(refs[0].below, "48 HU is at the published value");
        assert_eq!(liver_spleen(40.0, Some(0.0)).unwrap().ratio, None);
        assert_eq!(liver_spleen(f64::NAN, None), None);
    }
}
