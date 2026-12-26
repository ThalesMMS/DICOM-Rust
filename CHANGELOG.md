# Change log

All notable changes to this package are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the package
follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html) as
described in [VERSIONING.md](VERSIONING.md), which also says what counts as
a breaking change and what each release must pass.

Each release ends with a "Release gates" note: the result of the
hour-per-target fuzz run, the public API diff against the previous version
and the minimum supported Rust version.

## [0.5.0] - 2026-12-26

### Breaking

- Use `nrrd::segments` and `LabelmapSegment`, `ReadAtSource` and
  `read_at_source`, `StraightRgba` image and raster types, `ClinicalVrPreset`
  and `rtplan::OptionalFloats`. The display option `legacy` is now `lenient`.
- Update struct literals for DICOMweb API keys, TLS certificate pins and
  client resolvers, plaque edge thresholds and JPEG reduced precision.
  Remove header sizes from frame, view and volume descriptors and
  `legacy` from `MeasurementReport`.
- Update matches on missing data, DIMSE instance store errors and image
  variants. `CaptureKind::Other` also has a new discriminant.
- `HttpsIdentity`, `GetOptions`, OIDC `HttpClient` and XDS-I `HttpOptions`
  no longer implement `UnwindSafe` or `RefUnwindSafe`.
- Removed JPEG 2000 `Quality`, NIfTI and RT Plan dump helpers, VPS
  `read_with_options`, legacy GSPS table helpers, `adjust_vr_window`
  and several ROI geometry helpers.

### Added

- DICOMweb request attempt reporting, API keys and TLS client certificate
  selection. Association servers can limit the wait for the first byte.
- SEG decoding progress, volume label styles and surfaces, and plaque
  stenosis measurements between selected positions.

### Fixed

- Detect missing UIDs, overlapping pages and excessive QIDO-RS results.
- Require `serde_json` 1.0.157 or later for tests.

### Changed output

- JPEG decoding now defaults to `MarkerOrPhotometric`. For three-component
  images without colour markers, select `Guess` for the previous behaviour.
- Updated the in-plane 5×5 smoothing kernel, volume lighting and CT presets.
  NIfTI sidecars now use `dicom-rust.nifti.sidecar/v1`.

### Release gates

- Rust 1.88. The public API snapshot reflects the breaking changes above.
- The hour-long run for each fuzz target and native Linux and Windows test
  runs are pending.

## [0.4.0] - 2026-12-20

### Breaking

- Update struct literals for new fields in frame and acquisition metadata,
  JPEG 2000 codestreams, de-identification, presentation states, print and
  C-STORE options, plaque measurements and structured reports.
- Exhaustive matches must handle new variants of JPEG `ColorConversion`,
  `DecoderRegistry`, Upper Layer `Kind` and perfusion `Method`.
  `Method::ALL` now includes `DelayCorrected` and has four entries.

### Added

- Deflated Image Frame support, layered JPEG 2000 encoding, JPEG XL and
  cine inspection, seekable NIfTI frames and compressed SEG decoding.
- Spectral CT and MR protocol metadata, T1 and Tofts fitting, synthetic
  diffusion images and delay-corrected perfusion.
- Interactive DICOMweb retrieval, XDS-I cross-gateway access, MLLP channels
  and TLS support for print listeners.

### Fixed

- Correct lossless JPEG prediction after restarts, retain rounded slice
  origins and preserve long structured report codes.
- Require `p521` 0.14.1 or later in the 0.14 series.

### Changed output

- Binary SEG masks use continuous bit packing across frames. Header reads
  return frame geometry without decoding masks.
- Grayscale rendering applies modality and VOI lookup tables at the stored
  precision. Reformatting avoids an extra sample at exact spacing multiples.
- GSPS writes Laterality once. Large RT contours use UN to retain decimal
  coordinates. Worklist queries write nested tags in order.

### Release gates

- Rust 1.88. The public API snapshot includes the breaking changes above.
- The hour-long run for each fuzz target and native Linux and macOS test
  runs are pending.

## [0.3.0] - 2026-12-11

### Breaking

- New public fields on structs that callers build with a literal:
  - `net::mllp::ServerOptions::on_unparsed`; `on_error` is now declared
    with the named type `net::mllp::OnError` (the same callback);
  - `net::xdsi::ClientConfig::registry_endpoint` and `responding_gateways`;
  - `pet::Metadata`: `acquisition`, `administration_date`,
    `inconsistent_attributes`, `patient_height_m`, `patient_sex`,
    `radiopharmaceutical_items`, `recorded_glucose`, `series_time` and
    `series_time_ok`;
  - `roi::voi_peak::PeakResult`: `maximum_point`, `outside_voi_volume_mm3`
    and `tied_maxima`;
  - `seg::Segment` and `surfaceseg::segment::Segment`: `tracking_id` and
    `tracking_uid`;
  - `sr::measurement_export::ViewerMeasurement`: `finding_sites` and
    `finding_site_laterality`; `sr::measurement_report::MeasurementGroup`:
    `finding_site_laterality`.
- New variants of exhaustive enums: `net::fhir::Error::Resource`;
  `net::xdsi::Operation::Query`, `RetrieveDocument`, `CrossGatewayQuery`
  and `CrossGatewayRetrieve`.

### Added

- Breast imaging: `mammo` (view, laterality and image kind of an object:
  acquired 2D, synthesized 2D, tomosynthesis volume or slab, and the links
  between them) and `sr::breast_imaging` (TID 4200 as typed fields: build,
  read back and check).
- PET: `pet::acquisition` (what identifies a PET acquisition and the
  comparison of two series by it), blood-glucose correction and named SUV
  normalizations (`GlucoseCorrection`, `SuvNormalization`, `SuvFactor`),
  `pet::mtv` (metabolic tumour volume and total lesion glycolysis) and
  `pet::percist` (metabolic response by a versioned rule set).
- Perfusion: `perfusion` (`curves`, `deconv`, `leakage`, `signal`),
  bolus-tracking perfusion from CT and DSC MR with leakage correction.
- Vessels along CPR centerlines: `render::cpr_path_set` (several named
  centerlines of one volume and their branches), `render::cpr_route_check`
  (where a route leaves the lumen), `roi::cpr_stretch`, `roi::cpr_plaque`,
  `roi::cpr_wall`, `roi::cpr_stenosis` (the degree of a narrowing and its
  TID 1500 report), `roi::cpr_struts` (the ring of a stent's struts, with
  per-path counts of sections where it was found or missed) and
  `roi::vessel_tube`.
- Quantitative ROI modules: `roi::mineral_density`,
  `roi::body_composition`, `roi::vertebral_height`, `roi::mask_section`
  and `roi::reflect` (an ROI reflected by a plane); `roi::calcium::protocol`
  (the acquisition and method parameters a calcium score depends on).
- `render::palette` (a colour table from control points, with a validated
  text form) and `render::volume_isolate` (a copy of a volume that keeps
  the voxels of a mask).
- `imagebuild`: a colour overlay series of a segmentation, one RGB
  Secondary Capture per original slice that keeps its geometry and
  references the slice and the segmentation (`OverlayBuilder`,
  `build_overlay_series`).
- `pixel::capabilities`: what this build does with each transfer syntax
  (read, decode, encode, lossy or lossless, and the feature of each codec).
- Derived objects: `derivation::identity` (references and provenance of a
  derived object and the rules it must follow) and `derivation::corrected`
  (a corrected copy with new identifiers and a reference to the original).
- Presentation and key objects: `gsps::softcopy` (the colour, pseudo-colour,
  blending and other softcopy presentation state classes) and
  `sr::kos_presentation` (presentation states selected with the images of
  a Key Object Selection).
- Structured reports: `sr::coverage` (what a reader took from an SR
  document and what it left) and `sr::dose_report` (X-Ray Radiation Dose
  SR reading); finding sites and laterality in measurement reports.
- HL7 v2: typed imaging orders (ORM^O01, OMI^O23), unsolicited results
  (ORU^R01), visit and account events, and an MLLP callback for messages
  that cannot be parsed.
- FHIR: SMART token requests (`net::fhir::token`), including client
  credentials with a signed assertion; a DiagnosticReport by id or by a
  conditional update on its identifier.
- XDS-I: a registry endpoint of its own, and Cross Gateway Query and
  Retrieve (ITI-38, ITI-39) through responding gateways.
- Print Management: a listening Print Management SCP with a spool and a
  backend chosen per association (`printmgmt::PrintListener`, `Spool`).
- Diffusion and relaxometry additions in `mrdiffusion`; `seg::Segment`
  tracking identifiers.

### Fixed

- JPEG 2000 and HTJ2K: the check that refuses a multi-component transform
  on YCbCr data reads the tiles' own coding style markers and the main
  header instead of visiting every tile. A code stream whose tile origin
  lies past the image wrapped the grid to billions of tiles, and the
  check ran until the fuzzers timed out.

### Release gates

- Tests, Clippy with warnings denied (default, no and all features),
  rustfmt, the build without default features, the unsafe check, the
  NOTICES check, the documentation build and `cargo publish --dry-run`
  pass on this commit. The library builds on Rust 1.88.
- Public API: 2100 lines added to `api/public-api.txt` since 0.2.0 and one
  changed (`net::mllp::ServerOptions::on_error`, now the named type). The
  new public fields and enum variants above are why this release raises
  the minor version.
- Fuzzing: all 30 fuzz targets ran for one hour each under libFuzzer, eight
  at a time (14.3 billion executions), with no crash, timeout, leak or
  out-of-memory report.
- Minimum supported Rust version: 1.88, unchanged.

## [0.2.0] - 2026-11-26

### Breaking

- New public fields on structs that callers can build with a literal:
  `seg::Document::pixel_padding_value`, `sr::Document::series_retrieval`,
  `mesh::surface_nets::LabelSurface::unresolved_cells`,
  `net::ul::AssociationServerOptions::on_accept_error` and
  `net::ul::AssociationServerMetrics::accept_errors`. Code that names every
  field needs the new ones, or `..Default::default()`.
- Default limits on input that 0.1.0 accepted without a bound. A C-STORE
  data set is capped at `net::dimse::DEFAULT_STORAGE_MAX_DATA_SET_BYTES`
  (2 GiB) when `max_data_set_bytes` is 0; `i64::MAX` lifts the cap. A
  C-GET accepts at most `DEFAULT_C_GET_MAX_SUB_OPERATIONS` (65 535)
  sub-operations, and each of its data sets has the same 2 GiB cap; set
  `with_c_get_max_sub_operations`, `with_c_get_max_data_set_bytes` and
  `with_c_get_max_total_bytes` to change them.
- HTJ2K (1.2.840.10008.1.2.4.201, .202, .203) and JPEG XL (.4.110, .111,
  .112) frames are always written as one fragment each, as PS3.5 A.4.4
  and A.4.12 require. A `max_fragment_bytes` smaller than a frame is
  refused for these syntaxes instead of splitting the frame.
- MetaImage files with `FileFormatVersion` above 1 are refused as
  unsupported. Version 1 files take `ElementOrigin` and `ElementDirection`
  and no longer read the version 0 aliases.

### Added

- `sr::SeriesRetrieval`: the Retrieve URL (0008,1190) of each referenced
  series in a Key Object Selection or SR document, read and written. XDS-I
  manifests accept one Retrieve URL value; it is never followed.
- `seg::label_map_background`: for a label map, the background is the
  Pixel Padding Value (0028,0120) when present. Without it, segment 0 stays
  the background. Pixel Padding Value is read and written for label maps.
- `pixel::frame_reader::FrameReader::raw_frame_view`: a frame's bytes,
  borrowed from the file buffer where they are contiguous.
- `net::ul::AcceptErrorHandler`: a callback for accept failures of the
  association server.
- MPPS code items: `mpps::TAG_LONG_CODE_VALUE`, `TAG_URN_CODE_VALUE` and
  `TAG_CODING_SCHEME_VERSION`.
- `object::dict::EDITION` and
  `metaimage::WARNING_PARENT_TRANSFORM_IGNORED`.
- Decode recovery: `pixel::transcode::DIAGNOSTIC_HIGH_BIT_ZERO` and
  `DIAGNOSTIC_BITS_ALLOCATED_12_AS_16`.
- NRRD: the `NRRD0006` magic, the 2D spaces `right-up` and `right-down`,
  and `data file: SKIPLIST`.
- A registration benchmark: one SyN run and one masked FFT correlation.

### Changed

- The data dictionary and UID registry follow PS3.6 2026e. Four data
  elements changed:
  - (0020,9168) was added;
  - (0010,0047), (0014,4106) and (0014,6025) now have VM 1.

  The CT For Processing storage classes are in the registry. RT Dose and
  Parametric Map storage are typed as image storage.
- The association server keeps listening after a transient accept error,
  such as running out of descriptors or memory, or a connection reset
  during accept. Until the next good accept it waits 5 ms, doubling up to
  1 s, between attempts. Live associations are not touched. A thread that
  cannot be started ends only its own connection.
- The SyN and masked FFT registrations are faster.
  The masked FFT transforms use the worker budget.
- SurfaceNets visits only the cells between the first and last label change
  of each row.

### Fixed

- The writer refuses a value, string, fragment, item or sequence length of
  0xFFFFFFFF bytes or more. Before, it truncated the length to 32 bits.
  Encapsulated documents and legacy multi-frame Pixel Data are covered too.
- Number of Frames, and the other numeric strings read as text, accept NUL
  padding. Multi-frame files whose frame count is NUL-padded were refused.
- ISO 2022: in JIS X 0208 and JIS X 0212, characters whose first byte is
  `=`, `^` or `\` are decoded instead of refused. A character whose
  single-byte code is a delimiter is encoded only in a repertoire where it
  is not one. Each Person Name value restarts in the alphabetic group.
- JPEG 2000: YBR_FULL and YBR_FULL_422 code streams decode to RGB.
- The decode recovery repairs High Bit 0 together with the bit-count mask
  repair. It reads Bits Allocated 12 by length, as packed or as 16-bit
  words, and refuses other lengths.
- MPPS code items: exactly one of Code Value, Long Code Value or URN Code
  Value is required. Coding Scheme Designator goes only with the first two.
- UTC offsets are accepted only from -1200 to +1400, and -0000 is refused,
  in query matching, date-time values and Timezone Offset From UTC.
- The ITK reader names `BSplineTransform_double_3_3_1` as an unsupported
  spline order.
- STL: a binary file is read whenever its length holds whole facets, even
  when the facet count is wrong. The facet normal is no longer checked.
- Signed distance welds coincident vertices before it computes
  pseudo-normals. A mesh given as a triangle soup has the same sign as its
  welded form.
- SurfaceNets gives a manifold surface where voxels touch along an edge or
  at a corner. `mesh::locator` returns the closest point for queries whose
  squared distance overflows, and `None` for NaN or infinite queries.
- The native frame sink grows its buffer behind the bytes it has received.
  Before, it allocated the whole declared frame first.
- DICOM JSON: deep nesting is measured iteratively before the recursive
  decode. A deeply nested data set returns a depth error instead of
  overflowing the stack.

### Changed output

- HTJ2K and JPEG XL files written with a fragment cap smaller than a frame
  were split across fragments before; they are now refused (see
  Breaking).
- Label map segmentations with a Pixel Padding Value: masks, ROIs and
  resampled label stacks take that value as the background, and segment 0
  as an ordinary segment.

### Release gates

- Tests, Clippy with warnings denied, rustfmt, the build without default
  features, the unsafe check and the NOTICES check pass on this commit. The
  library builds on Rust 1.88.
- Public API: 23 lines added to `api/public-api.txt` since 0.1.0, and none
  removed or changed. The new public fields above are why this release
  raises the minor version.
- Fuzzing: the hour-per-target run has not been done for this release yet.
- Minimum supported Rust version: 1.88, unchanged.

## [0.1.0] - 2026-11-24

First release.

### Added

- Part 10 files and data sets: reading, writing, transfer syntaxes, the
  data dictionary, character sets, DICOM JSON and XML, DICOMDIR, validation
  and de-identification.
- Pixel Data: native and RLE, JPEG baseline, extended and lossless, JPEG-LS,
  JPEG 2000 and HTJ2K, JPEG XL; decoding, encoding and transcoding.
- Display and rendering: grayscale and colour pipelines, presentation
  states, volume assembly, multiplanar and volume rendering, ROIs, filters,
  meshes, registration, segmentations and RT objects.
- Networking: the DICOM Upper Layer with TLS, DIMSE services as user and
  provider, MLLP, and DICOMweb client and server with OpenID Connect and
  audit logging.
- PS3.16 terminology and Structured Reporting, digital signatures and
  reversible de-identification.
- Features per area (`net`, `tls`, `dicomweb`, `jpeg`, `jpeg-lossless`,
  `jpeg-ls`, `jpeg2000`, `jpeg-xl`, `codecs`, `render`, `codes`, `dsig`,
  `deid-encrypted`), all on by default. Without default features the crate
  is the core: files, data sets, dictionaries, JSON/XML, DICOMDIR, native
  and RLE Pixel Data, display and metadata de-identification.
- Resource limits for untrusted input in one place (`limits::Limits`),
  applied by every read, every inflated stream, every decoder and the upper
  layer.
- Unsafe code confined to 12 items in 9 files; every other module carries
  `#![forbid(unsafe_code)]`.
- Fuzz targets over every path that reads untrusted bytes, a benchmark
  suite, the public API snapshot (`api/public-api.txt`) and `NOTICES`
  generated from `third_party/manifest.json`.

### Release gates

- Fuzzing: all 30 fuzz targets ran for one hour each under libFuzzer, eight
  at a time, with no crash, timeout, leak or out-of-memory report.
- Public API: first release; `api/public-api.txt` is the baseline for the
  next diff.
- Minimum supported Rust version: 1.88.

[0.4.0]: https://github.com/ThalesMMS/DICOM-Rust/compare/v0.3.0...437e42de4d16c5628a522b30584f61352d0d9019
[0.3.0]: https://github.com/ThalesMMS/dicom-rust/releases/tag/v0.3.0
[0.2.0]: https://github.com/ThalesMMS/dicom-rust/releases/tag/v0.2.0
[0.1.0]: https://github.com/ThalesMMS/dicom-rust/releases/tag/v0.1.0
