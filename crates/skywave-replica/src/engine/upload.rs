//! What the server's answers to an upload mean: where it goes on
//! ([`UploadResume`]), and what became of the image ([`ImageStaging`]) or file
//! ([`FileSend`]) it was for.

use skywave_proto::{ContentHash, UploadResult, WriteFileResult};

use crate::model::AttachmentRefusal;

/// Most PUTs one [`UploadResume`] asks for before it gives up.
pub(crate) const UPLOAD_ATTEMPTS: u32 = 3;

/// Why a file was not uploaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadRefusal {
    /// Over what the device sends or the server takes.
    TooLarge,
    /// The bytes sent are not those of the hash named.
    HashMismatch,
    /// The server's disk is low.
    DiskLow,
}

impl From<UploadRefusal> for AttachmentRefusal {
    fn from(refusal: UploadRefusal) -> AttachmentRefusal {
        match refusal {
            UploadRefusal::TooLarge => AttachmentRefusal::TooLarge,
            UploadRefusal::HashMismatch => AttachmentRefusal::HashMismatch,
            UploadRefusal::DiskLow => AttachmentRefusal::ServerDiskLow,
        }
    }
}

/// Refuses a file of `len` bytes over `max` before anything is sent.
pub fn check_upload_size(len: u64, max: u64) -> Result<(), UploadRefusal> {
    if len > max {
        Err(UploadRefusal::TooLarge)
    } else {
        Ok(())
    }
}

/// How an upload ended.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Uploaded {
    /// The server holds the file.
    Stored,
    Refused(UploadRefusal),
    /// The server's offset moved at every PUT: start over later, asking what
    /// it holds. Not a network fault: the server answered every PUT.
    GaveUp,
}

/// What to do after a PUT was answered.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterPut {
    /// PUT again, from [`UploadResume::from`].
    Again,
    Done(Uploaded),
}

/// One upload of a file, from where the server's partial of it ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadResume {
    len: u64,
    from: u64,
    puts: u32,
}

impl UploadResume {
    /// The upload of a file of `len` bytes, of which the server says it holds
    /// `held` from an interrupted one. More than the file has is no resume
    /// point: it starts from 0.
    pub fn new(len: u64, held: u64) -> UploadResume {
        let mut resume = UploadResume {
            len,
            from: 0,
            puts: 0,
        };
        resume.go_to(held);
        resume
    }

    /// The byte the next PUT starts at.
    pub fn from(&self) -> u64 {
        self.from
    }

    /// What to do now that the PUT from [`UploadResume::from`] was answered. An
    /// `OffsetMismatch` goes on from what the server has. A `HashMismatch`
    /// of a resumed PUT starts over from 0, as the server dropped its
    /// partial; one of a whole PUT is final. Either gives up
    /// ([`Uploaded::GaveUp`]) after [`UPLOAD_ATTEMPTS`] PUTs.
    pub fn after(&mut self, answer: &UploadResult) -> AfterPut {
        let refused = |refusal| AfterPut::Done(Uploaded::Refused(refusal));
        match answer {
            UploadResult::Stored { .. } => return AfterPut::Done(Uploaded::Stored),
            UploadResult::TooLarge => return refused(UploadRefusal::TooLarge),
            UploadResult::DiskLow => return refused(UploadRefusal::DiskLow),
            UploadResult::HashMismatch if self.from == 0 => {
                return refused(UploadRefusal::HashMismatch);
            }
            UploadResult::HashMismatch => self.from = 0,
            UploadResult::OffsetMismatch { have } => self.go_to(*have),
        }
        self.puts += 1;
        if self.puts < UPLOAD_ATTEMPTS {
            AfterPut::Again
        } else {
            AfterPut::Done(Uploaded::GaveUp)
        }
    }

    fn go_to(&mut self, held: u64) {
        self.from = if held <= self.len { held } else { 0 };
    }
}

/// What staging one image of a message came to.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageStaging {
    /// The server holds the image.
    Staged,
    /// A low disk stopped the upload. What the message does then is
    /// [`MessageStaged::after_image`](crate::engine::staging::Staged::after_image)'s
    /// to say.
    DiskLow,
    /// The image cannot be staged, and why.
    Refused(AttachmentRefusal),
    /// Its upload gave up ([`Uploaded::GaveUp`]).
    GaveUp,
}

impl From<Uploaded> for ImageStaging {
    fn from(uploaded: Uploaded) -> ImageStaging {
        match uploaded {
            Uploaded::Stored => ImageStaging::Staged,
            Uploaded::Refused(UploadRefusal::DiskLow) => ImageStaging::DiskLow,
            Uploaded::Refused(
                refusal @ (UploadRefusal::TooLarge | UploadRefusal::HashMismatch),
            ) => ImageStaging::Refused(refusal.into()),
            Uploaded::GaveUp => ImageStaging::GaveUp,
        }
    }
}

/// What writing one file of a message into the workdir came to.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileWrite {
    /// The workdir holds the file's content at its name.
    Written,
    /// The workdir holds other content at its name, with this hash.
    Exists(ContentHash),
    /// The file cannot be written, and why.
    Refused(AttachmentRefusal),
    /// Its upload gave up ([`Uploaded::GaveUp`]).
    GaveUp,
}

/// What to do after a write was answered.
#[must_use]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterWrite {
    /// The server lost the upload: upload the file whole, then write again.
    UploadAgain,
    Done(FileWrite),
}

/// One file of a message on its way into the workdir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSend {
    content: ContentHash,
    uploaded_again: bool,
}

impl FileSend {
    /// The sending of a file that holds `content`.
    pub fn new(content: ContentHash) -> FileSend {
        FileSend {
            content,
            uploaded_again: false,
        }
    }

    /// Refuses a device copy that hashes to `found`, not to the file's
    /// content: what the user attached is gone.
    pub fn check_copy(&self, found: ContentHash) -> Result<(), AttachmentRefusal> {
        if found == self.content {
            Ok(())
        } else {
            Err(AttachmentRefusal::Missing)
        }
    }

    /// What a write's `answer` means. The same content already there counts
    /// as written, so a resend after a lost answer carries on. The first
    /// `NotStaged` uploads the file again; a second one refuses it.
    pub fn after_write(&mut self, answer: &WriteFileResult) -> AfterWrite {
        let refused = |reason| AfterWrite::Done(FileWrite::Refused(reason));
        match answer {
            WriteFileResult::Written { .. } | WriteFileResult::Same { .. } => {
                AfterWrite::Done(FileWrite::Written)
            }
            WriteFileResult::Exists { sha256, .. } if *sha256 == self.content => {
                AfterWrite::Done(FileWrite::Written)
            }
            WriteFileResult::Exists { sha256, .. } => AfterWrite::Done(FileWrite::Exists(*sha256)),
            WriteFileResult::NotStaged if !self.uploaded_again => {
                self.uploaded_again = true;
                AfterWrite::UploadAgain
            }
            WriteFileResult::DiskLow => refused(AttachmentRefusal::ServerDiskLow),
            WriteFileResult::NotStaged
            | WriteFileResult::IsADirectory
            | WriteFileResult::NotAFile
            | WriteFileResult::UnknownSession
            | WriteFileResult::WorkdirGone
            | WriteFileResult::NotAllowed
            | WriteFileResult::NotFound => refused(AttachmentRefusal::FileNotWritten),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STORED: UploadResult = UploadResult::Stored { size: 10 };

    fn moved(have: u64) -> UploadResult {
        UploadResult::OffsetMismatch { have }
    }

    #[test]
    fn a_file_over_the_limit_is_refused_before_it_is_sent() {
        assert_eq!(check_upload_size(10, 10), Ok(()));
        assert_eq!(check_upload_size(11, 10), Err(UploadRefusal::TooLarge));
    }

    #[test]
    fn an_upload_starts_where_the_servers_partial_ends() {
        assert_eq!(UploadResume::new(10, 4).from(), 4);
        assert_eq!(UploadResume::new(10, 10).from(), 10);
        assert_eq!(UploadResume::new(10, 11).from(), 0, "not of this file");
    }

    #[test]
    fn an_offset_mismatch_goes_on_from_what_the_server_has() {
        let mut upload = UploadResume::new(10, 4);
        assert_eq!(upload.after(&moved(7)), AfterPut::Again);
        assert_eq!(upload.from(), 7);
        assert_eq!(upload.after(&moved(11)), AfterPut::Again);
        assert_eq!(upload.from(), 0);
        assert_eq!(upload.after(&STORED), AfterPut::Done(Uploaded::Stored));
    }

    #[test]
    fn an_offset_that_keeps_moving_gives_up() {
        let mut upload = UploadResume::new(10, 0);
        assert_eq!(upload.after(&moved(1)), AfterPut::Again);
        assert_eq!(upload.after(&moved(2)), AfterPut::Again);
        assert_eq!(upload.after(&moved(3)), AfterPut::Done(Uploaded::GaveUp));
    }

    #[test]
    fn only_a_resumed_upload_starts_over_after_a_hash_mismatch() {
        let mut upload = UploadResume::new(10, 4);
        assert_eq!(upload.after(&UploadResult::HashMismatch), AfterPut::Again);
        assert_eq!(upload.from(), 0);
        assert_eq!(
            upload.after(&UploadResult::HashMismatch),
            AfterPut::Done(Uploaded::Refused(UploadRefusal::HashMismatch))
        );
    }

    #[test]
    fn a_refused_upload_is_over_at_once() {
        for (answer, refusal) in [
            (UploadResult::TooLarge, UploadRefusal::TooLarge),
            (UploadResult::DiskLow, UploadRefusal::DiskLow),
        ] {
            let done = AfterPut::Done(Uploaded::Refused(refusal));
            assert_eq!(UploadResume::new(10, 4).after(&answer), done);
        }
    }

    #[test]
    fn a_low_disk_refuses_a_file_but_not_an_image() {
        let low = UploadRefusal::DiskLow;
        assert_eq!(
            ImageStaging::from(Uploaded::Refused(low)),
            ImageStaging::DiskLow
        );
        assert_eq!(
            AttachmentRefusal::from(low),
            AttachmentRefusal::ServerDiskLow
        );
        assert_eq!(ImageStaging::from(Uploaded::Stored), ImageStaging::Staged);
        assert_eq!(ImageStaging::from(Uploaded::GaveUp), ImageStaging::GaveUp);
        assert_eq!(
            ImageStaging::from(Uploaded::Refused(UploadRefusal::HashMismatch)),
            ImageStaging::Refused(AttachmentRefusal::HashMismatch)
        );
    }

    #[test]
    fn a_copy_that_changed_is_missing() {
        let send = FileSend::new(ContentHash::of(b"mine"));
        assert_eq!(send.check_copy(ContentHash::of(b"mine")), Ok(()));
        assert_eq!(
            send.check_copy(ContentHash::of(b"other")),
            Err(AttachmentRefusal::Missing)
        );
    }

    #[test]
    fn the_same_content_in_the_workdir_counts_as_written() {
        let (mine, other) = (ContentHash::of(b"mine"), ContentHash::of(b"other"));
        let after =
            |sha256| FileSend::new(mine).after_write(&WriteFileResult::Exists { sha256, size: 4 });
        assert_eq!(after(mine), AfterWrite::Done(FileWrite::Written));
        assert_eq!(after(other), AfterWrite::Done(FileWrite::Exists(other)));
    }

    #[test]
    fn a_write_the_server_lost_the_upload_for_is_tried_once_more() {
        let mut send = FileSend::new(ContentHash::of(b"mine"));
        let not_staged = WriteFileResult::NotStaged;
        assert_eq!(send.after_write(&not_staged), AfterWrite::UploadAgain);
        assert_eq!(
            send.after_write(&not_staged),
            AfterWrite::Done(FileWrite::Refused(AttachmentRefusal::FileNotWritten))
        );
    }

    #[test]
    fn a_refused_write_refuses_the_file() {
        for (answer, reason) in [
            (WriteFileResult::DiskLow, AttachmentRefusal::ServerDiskLow),
            (
                WriteFileResult::NotAllowed,
                AttachmentRefusal::FileNotWritten,
            ),
        ] {
            assert_eq!(
                FileSend::new(ContentHash::of(b"mine")).after_write(&answer),
                AfterWrite::Done(FileWrite::Refused(reason))
            );
        }
    }
}
