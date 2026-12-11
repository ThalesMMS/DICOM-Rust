use dicom_rust::charset::{CharsetError, SpecificCharacterSet};
struct Case {
    name: &'static str,
    codes: &'static [&'static str],
    pn: bool,
    text: &'static str,
    raw: &'static [u8],
}
const CASES: &[Case] = &[
    Case {
        name: "IR 87 PN with a 3D first byte",
        codes: &["", "ISO 2022 IR 87"],
        pn: true,
        text: "Yamada^Haruko=山田^春子=やまだ^はるこ",
        raw:
            b"Yamada^Haruko=\x1b$B;3ED\x1b(B^\x1b$B=U;R\x1b(B=\x1b$B$d$^$@\x1b(B^\x1b$B$O$k$3\x1b(B",
    },
    Case {
        name: "IR 87 LO with a 5C first byte",
        codes: &["", "ISO 2022 IR 87"],
        pn: false,
        text: "棔子\\CT",
        raw: b"\x1b$B\\!;R\x1b(B\\CT",
    },
    Case {
        name: "IR 87 PN with a 5E first byte",
        codes: &["", "ISO 2022 IR 87"],
        pn: true,
        text: "Setsu=浙",
        raw: b"Setsu=\x1b$B^6\x1b(B",
    },
    Case {
        name: "IR 159 PN with 3D, 5E and 5C first bytes",
        codes: &["", "ISO 2022 IR 159"],
        pn: true,
        text: "A^B=彯^誶蠺",
        raw: b"A^B=\x1b$(D=!\x1b(B^\x1b$(D^!\\!\x1b(B",
    },
    Case {
        name: "IR 159 LO with a 5C first byte",
        codes: &["", "ISO 2022 IR 87", "ISO 2022 IR 159"],
        pn: false,
        text: "蠺\\山",
        raw: b"\x1b$(D\\!\x1b(B\\\x1b$B;3\x1b(B",
    },
];
#[test]
fn two_byte_g0_reads_delimiter_valued_first_bytes_as_characters() {
    for case in CASES {
        let set = SpecificCharacterSet::parse(case.codes).unwrap();
        let (decoded, replacing, encoded) = if case.pn {
            (
                set.decode_person_name(case.raw),
                set.decode_person_name_replacing(case.raw),
                set.encode_person_name(case.text),
            )
        } else {
            (
                set.decode(case.raw),
                set.decode_replacing(case.raw),
                set.encode(case.text),
            )
        };
        assert_eq!(decoded.as_deref(), Ok(case.text), "{}: decode", case.name);
        assert_eq!(
            replacing,
            (case.text.to_owned(), false),
            "{}: decode replacing",
            case.name
        );
        let encoded = encoded.unwrap_or_else(|e| panic!("{}: encode: {e}", case.name));
        assert_eq!(encoded, case.raw, "{}: encode", case.name);
        let again = if case.pn {
            set.decode_person_name(&encoded)
        } else {
            set.decode(&encoded)
        };
        assert_eq!(again.as_deref(), Ok(case.text), "{}: round trip", case.name);
    }
}
#[test]
fn a_real_delimiter_still_needs_the_initial_repertoire() {
    let set = SpecificCharacterSet::parse(&["", "ISO 2022 IR 87"]).unwrap();
    let err = set.decode(b"\x1b$B;3\r").unwrap_err();
    assert!(
        matches!(err, CharsetError::CodeExtension { offset: 5, .. }),
        "{err:?}"
    );
    let err = set.decode(b"\x1b$B;3\\").unwrap_err();
    assert!(
        matches!(err, CharsetError::CodeExtension { offset: 5, .. }),
        "{err:?}"
    );
}
#[test]
fn yen_sign_is_not_written_as_the_value_delimiter() {
    let set = SpecificCharacterSet::parse(&["ISO 2022 IR 13", "ISO 2022 IR 87"]).unwrap();
    assert!(matches!(
        set.encode("A¥B"),
        Err(CharsetError::Unrepresentable(_))
    ));
    assert!(matches!(
        set.encode_person_name("A¥B"),
        Err(CharsetError::Unrepresentable(_))
    ));
    let single = set.encode_single_value("A¥B").unwrap();
    assert_eq!(single, b"A\\B");
    assert_eq!(set.decode_single_value(&single).as_deref(), Ok("A¥B"));
    assert_eq!(set.encode("A\\B").unwrap(), b"A\\B");
}
#[test]
fn every_person_name_value_starts_alphabetic() {
    let set = SpecificCharacterSet::parse(&["", "ISO 2022 IR 87"]).unwrap();
    let valid = b"Yamada=\x1b$B;3ED\x1b(B\\Suzuki=\x1b$B;3ED\x1b(B";
    assert_eq!(
        set.decode_person_name(valid).as_deref(),
        Ok("Yamada=山田\\Suzuki=山田")
    );
    assert_eq!(
        set.encode_person_name("Yamada=山田\\Suzuki=山田").unwrap(),
        valid
    );
    assert!(matches!(
        set.decode_person_name(b"Yamada=\x1b$B;3ED\x1b(B\\\x1b$B;3ED\x1b(B"),
        Err(CharsetError::CodeExtension { .. })
    ));
    assert!(matches!(
        set.encode_person_name("Yamada=山田\\山田"),
        Err(CharsetError::Unrepresentable(_))
    ));
}
