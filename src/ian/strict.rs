use super::*;
pub fn validate_strict(ds: &Object) -> Result<()> {
    validate(Some(ds))?;
    let mut invalid = Vec::new();
    let mut only = |o: &Object, allowed: &[Tag]| {
        for e in o.elements() {
            if !allowed.contains(&e.tag()) || o.has_duplicate_parsed_tag(e.tag()) {
                add_tag(&mut invalid, e.tag());
            }
        }
    };
    only(
        ds,
        &[
            TAG_SPECIFIC_CHARACTER_SET,
            TAG_STUDY_INSTANCE_UID,
            TAG_REFERENCED_PERFORMED_PROCEDURE_STEP_SEQUENCE,
            TAG_REFERENCED_SERIES_SEQUENCE,
        ],
    );
    for step in ds
        .get_sequence(TAG_REFERENCED_PERFORMED_PROCEDURE_STEP_SEQUENCE)
        .unwrap_or_default()
    {
        only(
            &step,
            &[
                TAG_REFERENCED_SOP_CLASS_UID,
                TAG_REFERENCED_SOP_INSTANCE_UID,
                TAG_PERFORMED_WORKITEM_CODE_SEQUENCE,
            ],
        );
        for code in step
            .get_sequence(TAG_PERFORMED_WORKITEM_CODE_SEQUENCE)
            .unwrap_or_default()
        {
            only(
                &code,
                &[
                    TAG_CODE_VALUE,
                    TAG_CODING_SCHEME_DESIGNATOR,
                    TAG_CODE_MEANING,
                ],
            );
        }
    }
    for series in ds
        .get_sequence(TAG_REFERENCED_SERIES_SEQUENCE)
        .unwrap_or_default()
    {
        only(
            &series,
            &[TAG_SERIES_INSTANCE_UID, TAG_REFERENCED_SOP_SEQUENCE],
        );
        for instance in series
            .get_sequence(TAG_REFERENCED_SOP_SEQUENCE)
            .unwrap_or_default()
        {
            only(
                &instance,
                &[
                    TAG_REFERENCED_SOP_CLASS_UID,
                    TAG_REFERENCED_SOP_INSTANCE_UID,
                    TAG_INSTANCE_AVAILABILITY,
                    TAG_RETRIEVE_AE_TITLE,
                    TAG_RETRIEVE_LOCATION_UID,
                    TAG_RETRIEVE_URI,
                    TAG_RETRIEVE_URL,
                    TAG_STORAGE_MEDIA_FILE_SET_ID,
                    TAG_STORAGE_MEDIA_FILE_SET_UID,
                ],
            );
        }
    }
    if invalid.is_empty() {
        Ok(())
    } else {
        Err(Error::status_error(
            DIMSE_STATUS_INVALID_ATTRIBUTE_VALUE,
            invalid,
            Kind::InvalidDataSet,
        ))
    }
}
