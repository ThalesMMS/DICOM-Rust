use super::super::{
    ServerError, ServerLimits, default_server_limits,
    media::{DICOM_JSON, DICOM_XML},
};
use super::{
    classify_store_metadata_decode_error, decode_raw_array, trim_space_bytes, unsupported_media,
};
use crate::{
    dicomjson, dicomxml,
    net::dicomweb::{
        mimeheader::{MediaType, parse_media_type},
        multipart::{MultipartReader, PartReader, ReadErr, SliceReader, read_all},
        response::valid_multipart_boundary,
    },
    object::{Object, Tag, Value},
};
fn standard_parameters(media: &MediaType) -> bool {
    media
        .params
        .iter()
        .all(|(k, v)| k == "charset" && v.eq_ignore_ascii_case("utf-8"))
}
pub fn decode_workitems(media: &str, data: &[u8]) -> Result<Vec<Object>, ServerError> {
    let limits = default_server_limits();
    decode(media, data, &limits, limits.max_parts)
}
pub(super) fn decode(
    media: &str,
    data: &[u8],
    l: &ServerLimits,
    max: i64,
) -> Result<Vec<Object>, ServerError> {
    if data.len() as i64 > l.max_metadata_bytes {
        return Err(ServerError::ResourceLimit);
    }
    let mt = parse_media_type(media).map_err(|_| unsupported_media())?;
    let mut result = vec![];
    let mut add = |mut item: Object| {
        let mut bad = false;
        let mut non_ascii = false;
        let visited = item.walk_with(
            crate::object::WalkOptions {
                max_depth: l.max_json_depth,
                max_elements: l.max_json_values,
            },
            |_, e| {
                if e.tag().group == 2 || matches!(e.value, Value::BulkData(_)) {
                    bad = true;
                    return Err(crate::object::error::Error::new_kind(
                        crate::object::error::Kind::Other,
                        "invalid workitem attribute",
                    ));
                }
                if let Value::Strings(values) = &e.value {
                    non_ascii |= values.iter().any(|s| !s.is_ascii());
                }
                Ok(())
            },
        );
        if let Err(e) = visited {
            if !bad && e.is(crate::object::error::Kind::WalkResourceLimit) {
                return Err(ServerError::ResourceLimit);
            }
            return Err(ServerError::InvalidRequest);
        }
        let charset = Tag::new(8, 5);
        if non_ascii && !item.has(charset) {
            item.put(crate::derivedio::cs(charset, "ISO_IR 192"));
        }
        result.push(item);
        Ok(())
    };
    if mt.media_type.eq_ignore_ascii_case(DICOM_JSON) && standard_parameters(&mt) {
        let raw = trim_space_bytes(data);
        let entries = if raw.first() == Some(&b'[') {
            decode_raw_array(raw).ok_or(ServerError::InvalidRequest)?
        } else {
            vec![raw]
        };
        if entries.len() as i64 > max {
            return Err(ServerError::InvalidRequest);
        }
        for raw in entries {
            let opts = dicomjson::UnmarshalOptions {
                transfer_syntax: Some(crate::object::transfer::EXPLICIT_VR_LITTLE_ENDIAN),
                limits: dicomjson::Limits {
                    max_json_bytes: raw.len() as i64,
                    max_inline_binary_bytes: l.max_metadata_bytes,
                    max_total_binary_bytes: l.max_metadata_bytes,
                    max_sequence_depth: l.max_json_depth,
                    max_elements: l.max_json_values,
                    max_sequence_items: l.max_json_values,
                },
                ..Default::default()
            };
            add(dicomjson::unmarshal_text(raw, &opts)
                .map_err(|e| classify_store_metadata_decode_error(&e))?)?;
        }
    } else if mt.media_type.eq_ignore_ascii_case("multipart/related")
        && mt.param("type").eq_ignore_ascii_case(DICOM_XML)
        && mt
            .params
            .iter()
            .all(|(k, _)| matches!(k.as_str(), "type" | "boundary"))
        && valid_multipart_boundary(mt.param("boundary"))
    {
        let mut src = SliceReader::new(data);
        let mut reader =
            MultipartReader::new(&mut src, mt.param("boundary"), l.max_part_header_bytes);
        let mut count = 0;
        loop {
            let header = match reader.next_part() {
                Err(ReadErr::Eof) => break,
                Ok(h) => h,
                Err(_) => return Err(ServerError::InvalidRequest),
            };
            count += 1;
            if count > max {
                return Err(ServerError::InvalidRequest);
            }
            if header.values("Content-Type").len() != 1
                || !header.values("Content-Encoding").is_empty()
                || !header.values("Content-Transfer-Encoding").is_empty()
            {
                return Err(unsupported_media());
            }
            let part =
                parse_media_type(header.get("Content-Type")).map_err(|_| unsupported_media())?;
            if !part.media_type.eq_ignore_ascii_case(DICOM_XML) || !standard_parameters(&part) {
                return Err(unsupported_media());
            }
            let (bytes, error) = read_all(&mut PartReader {
                multipart: &mut reader,
            });
            if error.is_some() {
                return Err(ServerError::InvalidRequest);
            }
            let mut opts = dicomxml::UnmarshalOptions {
                limits: dicomxml::Limits {
                    max_xml_bytes: l.max_metadata_bytes,
                    max_value_bytes: l.max_json_value_bytes,
                    max_inline_binary_bytes: l.max_json_value_bytes,
                    max_total_binary_bytes: l.max_metadata_bytes,
                    max_sequence_depth: l.max_json_depth,
                    max_elements: l.max_json_values,
                    max_sequence_items: l.max_json_values,
                },
                ..Default::default()
            };
            add(dicomxml::unmarshal_text(&bytes, &mut opts)
                .map_err(|e| classify_store_metadata_decode_error(&e))?)?;
        }
    } else {
        return Err(unsupported_media());
    }
    Ok(result)
}
