use super::{
    ByteRead, Client, ClientError, DICOM_OBJECT_POLICY, PartStream, ReadErr, Response, status_error,
};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
struct Pending<'a> {
    directory: &'a Path,
    files: Vec<PathBuf>,
    complete: bool,
}
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        if !self.complete {
            for file in &self.files {
                let _ = fs::remove_file(file);
            }
            let _ = fs::remove_dir(self.directory);
        }
    }
}
fn storage_error(error: std::io::Error) -> ClientError {
    ClientError::Other(format!("cannot stage DICOMweb response ({})", error.kind()))
}
impl Client {
    pub fn stage_response_objects(
        &self,
        response: &Response,
        body: &mut dyn ByteRead,
        directory: &Path,
    ) -> Result<Vec<PathBuf>, ClientError> {
        if !(200..300).contains(&response.status_code) {
            return Err(status_error(response));
        }
        fs::create_dir(directory).map_err(storage_error)?;
        let mut pending = Pending {
            directory,
            files: Vec::new(),
            complete: false,
        };
        let mut policy = DICOM_OBJECT_POLICY;
        policy.require_multipart = true;
        let mut buffer = vec![0; 64 * 1024];
        self.stream_object_parts(response, body, &policy, &mut |part: PartStream<'_>| {
            let path = directory.join(format!("{:08}.dcm", pending.files.len() + 1));
            let mut out = fs::File::create_new(&path).map_err(storage_error)?;
            pending.files.push(path);
            let mut written = false;
            loop {
                let (n, error) = part.reader.read(&mut buffer);
                if n != 0 {
                    out.write_all(&buffer[..n]).map_err(storage_error)?;
                    written = true;
                }
                match error {
                    Some(ReadErr::Eof) if written => return out.flush().map_err(storage_error),
                    Some(ReadErr::Eof) => {
                        return Err(ClientError::Other("empty DICOM part".into()));
                    }
                    Some(e) => return Err(ClientError::Read(e)),
                    None if n == 0 => return Err(ClientError::Read(ReadErr::UnexpectedEof)),
                    None => {}
                }
            }
        })?;
        pending.complete = true;
        Ok(std::mem::take(&mut pending.files))
    }
}
