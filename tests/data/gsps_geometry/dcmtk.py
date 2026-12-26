from pathlib import Path
from subprocess import run
import sys
from pydicom import FileDataset, FileMetaDataset
from pydicom.uid import ExplicitVRLittleEndian, SecondaryCaptureImageStorage
root = Path(sys.argv[1])
root.mkdir(exist_ok=True, parents=True)
image = root / "image.dcm"
meta = FileMetaDataset()
meta.TransferSyntaxUID = ExplicitVRLittleEndian
ds = FileDataset(str(image), {}, file_meta=meta, preamble=bytes(128))
ds.SOPClassUID = SecondaryCaptureImageStorage
ds.SOPInstanceUID = "1.2.826.0.1.3680043.10.1010.475.1.1"
ds.StudyInstanceUID = "2.25.884"
ds.SeriesInstanceUID = "2.25.8841"
ds.PatientName = "Synthetic"
ds.PatientID = "SYN"
ds.Modality = "OT"
ds.PhotometricInterpretation = "MONOCHROME2"
ds.SamplesPerPixel = 1
ds.Rows, ds.Columns = 8, 32
ds.BitsAllocated = ds.BitsStored = 8
ds.HighBit = 7
ds.PixelRepresentation = 0
ds.WindowCenter, ds.WindowWidth = 128, 256
ds.PixelData = bytes(range(256))
ds.save_as(image, enforce_file_format=True)
for rotation in (0, 90, 180, 270):
    for flip in ("Y", "N"):
        name = f"{rotation}{flip}"
        state = root / (name + ".dcm")
        run(["dcmpsmk", image, state], check=True)
        run(["dcmodify", "-nb", "-i", f"(0070,0042)={rotation}",
             "-i", f"(0070,0041)={flip}", state], check=True)
        run(["dcmp2pgm", "-p", state, image, root / (name + ".pgm")], check=True)
