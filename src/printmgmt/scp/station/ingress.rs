use super::*;
use crate::net::ul::PDataValue;
const HEADER_LIMIT: usize = 1 << 20;
#[derive(Debug, Clone, Copy)]
pub struct Allowance {
    pub raw: usize,
    pub resident: usize,
}
pub struct Admission {
    context: u8,
    explicit: bool,
    allowance: Allowance,
    bytes: Vec<u8>,
    offset: usize,
    needed: usize,
    dimensions: [Option<usize>; 4],
    pixel_length: Option<usize>,
    remaining: usize,
    seen: usize,
    final_fragment: bool,
    failure: Option<u16>,
}
impl Admission {
    pub fn for_set(
        pc: &AcceptedContext,
        req: &NormalizedRequest,
        slots: &HashMap<String, Allowance>,
    ) -> std::result::Result<Self, u16> {
        if req.command_field != N_SET_RQ
            || req.command_data_set_type != dimse::DATA_SET_PRESENT
            || !matches!(
                req.sop_class_uid.as_str(),
                GRAYSCALE_IMAGE_BOX_UID | COLOR_IMAGE_BOX_UID
            )
            || !allowed_command(&pc.abstract_syntax_uid, &req.sop_class_uid)
        {
            return Err(dimse::STATUS_UNRECOGNIZED_OPERATION);
        }
        let explicit = match pc.transfer_syntax_uid.as_str() {
            crate::net::ul::EXPLICIT_VR_LITTLE_ENDIAN => true,
            crate::net::ul::IMPLICIT_VR_LITTLE_ENDIAN => false,
            _ => return Err(STATUS_INVALID_ATTRIBUTE_VALUE),
        };
        let limit = *slots
            .get(&req.sop_instance_uid)
            .ok_or(STATUS_NO_SUCH_SOP_INSTANCE)?;
        Ok(Self::new(pc.id, explicit, limit))
    }
    pub fn new(context: u8, explicit: bool, allowance: Allowance) -> Self {
        Self {
            context,
            explicit,
            allowance,
            bytes: Vec::new(),
            offset: 0,
            needed: 8,
            dimensions: [None; 4],
            pixel_length: None,
            remaining: 0,
            seen: 0,
            final_fragment: false,
            failure: None,
        }
    }
    pub fn failure(&self) -> Option<u16> {
        self.failure
    }
    pub fn seen(&self) -> usize {
        self.seen
    }
    pub fn message(&self) -> Option<&[u8]> {
        (self.final_fragment && self.failure.is_none()).then_some(&self.bytes)
    }
    pub fn receive(&mut self, pdv: &PDataValue) {
        if self.failure.is_some() {
            return;
        }
        let result =
            if pdv.presentation_context_id != self.context || pdv.is_command || self.final_fragment
            {
                Err(STATUS_INVALID_ATTRIBUTE_VALUE)
            } else {
                self.append(&pdv.data, pdv.is_last)
            };
        if let Err(status) = result {
            self.bytes = Vec::new();
            self.failure = Some(status);
        }
    }
    fn append(&mut self, mut input: &[u8], last: bool) -> std::result::Result<(), u16> {
        while !input.is_empty() {
            if self.remaining != 0 {
                let n = input.len().min(self.remaining);
                self.bytes.extend_from_slice(&input[..n]);
                self.offset += n;
                self.remaining -= n;
                self.seen += n;
                input = &input[n..];
                continue;
            }
            let n = (self.needed - (self.bytes.len() - self.offset)).min(input.len());
            if self.bytes.len() - self.seen + n > HEADER_LIMIT {
                return Err(STATUS_RESOURCE_LIMITATION);
            }
            self.bytes.extend_from_slice(&input[..n]);
            input = &input[n..];
            if self.bytes.len() - self.offset == self.needed {
                self.header()?;
            }
        }
        if last
            && (self.remaining != 0
                || self.offset != self.bytes.len()
                || self.pixel_length.is_none())
        {
            return Err(STATUS_INVALID_ATTRIBUTE_VALUE);
        }
        self.final_fragment = last;
        Ok(())
    }
    fn header(&mut self) -> std::result::Result<(), u16> {
        let bytes = &self.bytes[self.offset..];
        let word = |i: usize| u16::from_le_bytes([bytes[i], bytes[i + 1]]);
        let field = Tag::new(word(0), word(2));
        let mut vr = None;
        let mut start = 4;
        if self.explicit && word(0) != 0xfffe {
            let ty = Vr::parse(&bytes[4..6]).ok_or(STATUS_INVALID_ATTRIBUTE_VALUE)?;
            vr = Some(ty);
            start = if ty.uses_long_explicit_length() { 8 } else { 6 };
        }
        let head = if start == 8 { 12 } else { 8 };
        if bytes.len() < head {
            self.needed = head;
            return Ok(());
        }
        let length = if start == 6 {
            usize::from(word(6))
        } else {
            u32::from_le_bytes(bytes[start..start + 4].try_into().unwrap()) as usize
        };
        let sequence = vr == Some(Vr::SQ)
            || (!self.explicit
                && matches!(
                    field,
                    TAG_BASIC_GRAYSCALE_IMAGE_SEQUENCE
                        | TAG_BASIC_COLOR_IMAGE_SEQUENCE
                        | TAG_REFERENCED_PRESENTATION_LUT
                ));
        let mut advance = head;
        if field == TAG_PIXEL_DATA {
            if self.pixel_length.is_some() || vr.is_some_and(|v| !matches!(v, Vr::OB | Vr::OW)) {
                return Err(STATUS_INVALID_ATTRIBUTE_VALUE);
            }
            if length > self.allowance.raw {
                return Err(STATUS_RESOURCE_LIMITATION);
            }
            let [Some(rows), Some(cols), Some(samples), Some(bits)] = self.dimensions else {
                return Err(STATUS_INVALID_ATTRIBUTE_VALUE);
            };
            if rows == 0 || cols == 0 || !matches!(samples, 1 | 3) || !matches!(bits, 8 | 16) {
                return Err(STATUS_INVALID_ATTRIBUTE_VALUE);
            }
            let pixels = rows.checked_mul(cols).ok_or(STATUS_RESOURCE_LIMITATION)?;
            if pixels.saturating_mul(3) > self.allowance.resident {
                return Err(STATUS_INSUFFICIENT_PRINTER_MEMORY);
            }
            let raw = pixels
                .checked_mul(samples * (bits / 8))
                .ok_or(STATUS_RESOURCE_LIMITATION)?;
            if length != raw.saturating_add(raw % 2) {
                return Err(STATUS_INVALID_ATTRIBUTE_VALUE);
            }
            self.pixel_length = Some(length);
            self.remaining = length;
        } else if !sequence && word(0) != 0xfffe {
            if length > HEADER_LIMIT {
                return Err(STATUS_RESOURCE_LIMITATION);
            }
            advance += length;
            if bytes.len() < advance {
                self.needed = advance;
                return Ok(());
            }
            if let Some(i) = [
                TAG_ROWS,
                TAG_COLUMNS,
                TAG_SAMPLES_PER_PIXEL,
                TAG_BITS_ALLOCATED,
            ]
            .iter()
            .position(|&t| t == field)
            {
                if length != 2 || self.dimensions[i].is_some() || vr.is_some_and(|v| v != Vr::US) {
                    return Err(STATUS_INVALID_ATTRIBUTE_VALUE);
                }
                self.dimensions[i] = Some(usize::from(word(head)));
            }
        }
        self.offset += advance;
        self.needed = 8;
        Ok(())
    }
}
