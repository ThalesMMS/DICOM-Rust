# Change log

All notable changes to this package are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the package
follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html) as
described in [VERSIONING.md](VERSIONING.md), which also says what counts as
a breaking change and what each release must pass.

Each release ends with a "Release gates" note: the result of the
hour-per-target fuzz run, the public API diff against the previous version
and the minimum supported Rust version.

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

[0.2.0]: https://github.com/ThalesMMS/dicom-rust/releases/tag/v0.2.0
[0.1.0]: https://github.com/ThalesMMS/dicom-rust/releases/tag/v0.1.0
