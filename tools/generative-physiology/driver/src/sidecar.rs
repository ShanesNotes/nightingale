use crate::archive::IdentityDigests;
use crate::capture::Firing;
use crate::lens::LensChoice;
use crate::spec::{PostureEvent, Setting, Stamp, Trunk};
use core::fmt;
use ng_contract::{ByteReader, Compensated, CompiledBody, Digest, Legs, Malformed, SimTime};

const MAGIC: [u8; 8] = *b"ngside01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SidecarError {
    Truncated,
    UnknownFormat,
    Corrupt,
    Malformed,
    CheckpointDigestMismatch,
    ManifestMismatch,
    PrefixTableDigestMismatch,
    SourceCommitMismatch,
}

impl fmt::Display for SidecarError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => write!(f, "continuation sidecar is truncated"),
            Self::UnknownFormat => write!(f, "continuation sidecar has an unknown format"),
            Self::Corrupt => write!(f, "continuation sidecar fails its integrity digest"),
            Self::Malformed => write!(f, "continuation sidecar is malformed"),
            Self::CheckpointDigestMismatch => {
                write!(
                    f,
                    "checkpoint SHA-256 does not match recorded continuation sidecar (L1)"
                )
            }
            Self::ManifestMismatch => {
                write!(
                    f,
                    "bundle.txt manifest disagrees with checkpoint or sidecar digests (L1)"
                )
            }
            Self::PrefixTableDigestMismatch => {
                write!(
                    f,
                    "prefix .npy table SHA-256 disagrees with continuation sidecar (L1)"
                )
            }
            Self::SourceCommitMismatch => {
                write!(
                    f,
                    "branch source_commit disagrees with checkpoint producer source_commit"
                )
            }
        }
    }
}

impl From<Malformed> for SidecarError {
    fn from(_: Malformed) -> Self {
        Self::Malformed
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BeatEdgeState {
    pub at: SimTime,
    pub pressure: Compensated,
    pub filtration: Compensated,
    pub ejected: Compensated,
}

#[derive(Clone, Copy, Debug)]
pub struct SnapshotMeta<'a> {
    pub identity: IdentityDigests,
    pub lens: LensChoice,
    pub requested_at: Stamp,
    pub source_commit: &'a str,
    pub first_seal: Digest,
    pub refusals: u64,
    pub prefix_events: &'a [PostureEvent],
    pub prefix_file_digests: &'a [(String, Digest)],
}

#[derive(Clone, Debug, PartialEq)]
pub struct ContinuationSidecar {
    pub checkpoint_sha256: Digest,
    pub identity: IdentityDigests,
    pub lens: LensChoice,
    pub requested_at: Stamp,
    pub source_commit: String,
    pub first_seal: Digest,
    pub revision: u64,
    pub at: SimTime,
    pub seal: Digest,
    pub refusals: u64,
    pub beats_written: u64,
    pub phase: Compensated,
    pub beat_edge: Option<BeatEdgeState>,
    pub integrals: Vec<Compensated>,
    pub applications: Vec<(usize, u64)>,
    pub arrivals: Vec<(usize, u64)>,
    pub fired: Vec<Firing>,
    pub prefix_events: Vec<PostureEvent>,
    pub prefix_file_digests: Vec<(String, Digest)>,
    pub observer: Option<Vec<u8>>,
}

fn push_compensated(out: &mut Vec<u8>, value: Compensated) {
    for limb in value.bits() {
        out.extend_from_slice(&limb.to_be_bytes());
    }
}

fn push_str(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as u64).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
}

fn read_str<'b>(reader: &mut ByteReader<'b>) -> Result<&'b str, SidecarError> {
    let count = reader.count(1)?;
    core::str::from_utf8(reader.take(count)?).map_err(|_| SidecarError::Malformed)
}

fn encode_legs(legs: Legs) -> u64 {
    match legs {
        Legs::Horizontal => 0,
        Legs::SeatedDependent => 1,
        Legs::Standing => 2,
    }
}

fn decode_legs(code: u64) -> Result<Legs, SidecarError> {
    match code {
        0 => Ok(Legs::Horizontal),
        1 => Ok(Legs::SeatedDependent),
        2 => Ok(Legs::Standing),
        _ => Err(SidecarError::Malformed),
    }
}

fn encode_lens(lens: LensChoice) -> u64 {
    match lens {
        LensChoice::Arena => 0,
        LensChoice::Bedside => 1,
    }
}

fn decode_lens(code: u64) -> Result<LensChoice, SidecarError> {
    match code {
        0 => Ok(LensChoice::Arena),
        1 => Ok(LensChoice::Bedside),
        _ => Err(SidecarError::Malformed),
    }
}

impl ContinuationSidecar {
    /// Verifies checkpoint bytes against the sidecar's recorded digest before `Session::resume` (L1).
    pub fn verify_checkpoint(&self, checkpoint_bytes: &[u8]) -> Result<(), SidecarError> {
        if Digest::of_canonical(checkpoint_bytes) == self.checkpoint_sha256 {
            Ok(())
        } else {
            Err(SidecarError::CheckpointDigestMismatch)
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(self.checkpoint_sha256.as_bytes());
        body.extend_from_slice(self.identity.model.as_bytes());
        body.extend_from_slice(self.identity.packet.as_bytes());
        body.extend_from_slice(self.identity.resolution.as_bytes());
        body.extend_from_slice(self.identity.run_identity.as_bytes());
        body.extend_from_slice(&encode_lens(self.lens).to_be_bytes());
        body.extend_from_slice(&u64::from(self.requested_at.ms()).to_be_bytes());
        push_str(&mut body, &self.source_commit);
        body.extend_from_slice(self.first_seal.as_bytes());
        body.extend_from_slice(&self.revision.to_be_bytes());
        body.extend_from_slice(&self.at.nanoseconds().to_be_bytes());
        body.extend_from_slice(self.seal.as_bytes());
        body.extend_from_slice(&self.refusals.to_be_bytes());
        body.extend_from_slice(&self.beats_written.to_be_bytes());
        push_compensated(&mut body, self.phase);
        match self.beat_edge {
            None => body.extend_from_slice(&0u64.to_be_bytes()),
            Some(edge) => {
                body.extend_from_slice(&1u64.to_be_bytes());
                body.extend_from_slice(&edge.at.nanoseconds().to_be_bytes());
                push_compensated(&mut body, edge.pressure);
                push_compensated(&mut body, edge.filtration);
                push_compensated(&mut body, edge.ejected);
            }
        }
        body.extend_from_slice(&(self.integrals.len() as u64).to_be_bytes());
        for &total in &self.integrals {
            push_compensated(&mut body, total);
        }
        body.extend_from_slice(&(self.prefix_events.len() as u64).to_be_bytes());
        for event in &self.prefix_events {
            body.extend_from_slice(&u64::from(event.at.ms()).to_be_bytes());
            body.extend_from_slice(&i64::from(event.setting.trunk.get()).to_be_bytes());
            body.extend_from_slice(&encode_legs(event.setting.legs).to_be_bytes());
        }
        body.extend_from_slice(&(self.prefix_file_digests.len() as u64).to_be_bytes());
        for (name, file_digest) in &self.prefix_file_digests {
            push_str(&mut body, name);
            body.extend_from_slice(file_digest.as_bytes());
        }
        body.extend_from_slice(&(self.applications.len() as u64).to_be_bytes());
        for &(idx, rev) in &self.applications {
            body.extend_from_slice(&(idx as u64).to_be_bytes());
            body.extend_from_slice(&rev.to_be_bytes());
        }
        body.extend_from_slice(&(self.arrivals.len() as u64).to_be_bytes());
        for &(idx, rev) in &self.arrivals {
            body.extend_from_slice(&(idx as u64).to_be_bytes());
            body.extend_from_slice(&rev.to_be_bytes());
        }
        body.extend_from_slice(&(self.fired.len() as u64).to_be_bytes());
        for firing in &self.fired {
            push_str(&mut body, firing.stream.owner);
            push_str(&mut body, firing.stream.local);
            body.extend_from_slice(&firing.revision.to_be_bytes());
            body.extend_from_slice(&firing.at.nanoseconds().to_be_bytes());
        }
        match &self.observer {
            None => body.extend_from_slice(&0u64.to_be_bytes()),
            Some(bytes) => {
                body.extend_from_slice(&1u64.to_be_bytes());
                body.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
                body.extend_from_slice(bytes);
            }
        }
        let digest = Digest::of_canonical(&body);
        let mut out = Vec::with_capacity(MAGIC.len() + 32 + body.len());
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(digest.as_bytes());
        out.extend_from_slice(&body);
        out
    }

    pub fn decode(bytes: &[u8], body: &CompiledBody) -> Result<Self, SidecarError> {
        let header = MAGIC.len() + 32;
        if bytes.len() < MAGIC.len() {
            return Err(SidecarError::Truncated);
        }
        if bytes[..MAGIC.len()] != MAGIC {
            return Err(SidecarError::UnknownFormat);
        }
        let (head, payload) = bytes.split_at_checked(header).ok_or(SidecarError::Truncated)?;
        let expected_raw = Digest::from_bytes(
            *head[MAGIC.len()..]
                .first_chunk::<32>()
                .ok_or(SidecarError::Truncated)?,
        );
        if Digest::of_canonical(payload) != expected_raw {
            return Err(SidecarError::Corrupt);
        }
        let mut read = ByteReader::new(payload);
        let checkpoint_sha256 = read.digest()?;
        let identity = IdentityDigests {
            model: read.digest()?,
            packet: read.digest()?,
            resolution: read.digest()?,
            run_identity: read.digest()?,
        };
        if identity.model != body.model_hash().digest() {
            return Err(SidecarError::Malformed);
        }
        let lens = decode_lens(read.number()?)?;
        let req_ms = u32::try_from(read.number()?).map_err(|_| SidecarError::Malformed)?;
        let requested_at = Stamp::after_anchor_ms(req_ms).ok_or(SidecarError::Malformed)?;
        let source_commit = read_str(&mut read)?.to_string();
        let first_seal = read.digest()?;
        let revision = read.number()?;
        let at = read.time()?;
        let seal = read.digest()?;
        let refusals = read.number()?;
        let beats_written = read.number()?;
        let phase = read.compensated()?;
        let beat_edge = match read.number()? {
            0 => None,
            1 => Some(BeatEdgeState {
                at: read.time()?,
                pressure: read.compensated()?,
                filtration: read.compensated()?,
                ejected: read.compensated()?,
            }),
            _ => return Err(SidecarError::Malformed),
        };
        let integrals_len = read.count(16)?;
        if integrals_len != body.rows().len() {
            return Err(SidecarError::Malformed);
        }
        let mut integrals = Vec::with_capacity(integrals_len);
        for _ in 0..integrals_len {
            integrals.push(read.compensated()?);
        }
        let events_len = read.count(24)?;
        let mut prefix_events = Vec::with_capacity(events_len);
        for _ in 0..events_len {
            let ms = u32::try_from(read.number()?).map_err(|_| SidecarError::Malformed)?;
            let at = Stamp::after_anchor_ms(ms).ok_or(SidecarError::Malformed)?;
            let trunk_raw = i64::from_be_bytes(read.number()?.to_be_bytes());
            let trunk_i16 = i16::try_from(trunk_raw).map_err(|_| SidecarError::Malformed)?;
            let trunk = Trunk::thousandths(trunk_i16).ok_or(SidecarError::Malformed)?;
            let legs = decode_legs(read.number()?)?;
            prefix_events.push(PostureEvent {
                at,
                setting: Setting { trunk, legs },
            });
        }
        let digest_len = read.count(40)?;
        let mut prefix_file_digests = Vec::with_capacity(digest_len);
        for _ in 0..digest_len {
            let name = read_str(&mut read)?.to_string();
            let file_digest = read.digest()?;
            prefix_file_digests.push((name, file_digest));
        }
        let app_len = read.count(16)?;
        let mut applications = Vec::with_capacity(app_len);
        for _ in 0..app_len {
            let idx = usize::try_from(read.number()?).map_err(|_| SidecarError::Malformed)?;
            if idx >= prefix_events.len() {
                return Err(SidecarError::Malformed);
            }
            applications.push((idx, read.number()?));
        }
        let arr_len = read.count(16)?;
        let mut arrivals = Vec::with_capacity(arr_len);
        for _ in 0..arr_len {
            let idx = usize::try_from(read.number()?).map_err(|_| SidecarError::Malformed)?;
            if idx >= prefix_events.len() {
                return Err(SidecarError::Malformed);
            }
            arrivals.push((idx, read.number()?));
        }
        let fired_len = read.count(32)?;
        let mut fired = Vec::with_capacity(fired_len);
        for _ in 0..fired_len {
            let owner = read_str(&mut read)?;
            let local = read_str(&mut read)?;
            let stream = body
                .hazards()
                .find(|law| law.owner == owner && law.local == local)
                .ok_or(SidecarError::Malformed)?;
            let rev = read.number()?;
            let fired_at = read.time()?;
            fired.push(Firing {
                stream,
                revision: rev,
                at: fired_at,
            });
        }
        let observer = match read.number()? {
            0 => None,
            1 => {
                let len = read.count(1)?;
                Some(read.take(len)?.to_vec())
            }
            _ => return Err(SidecarError::Malformed),
        };
        read.finish()?;
        Ok(Self {
            checkpoint_sha256,
            identity,
            lens,
            requested_at,
            source_commit,
            first_seal,
            revision,
            at,
            seal,
            refusals,
            beats_written,
            phase,
            beat_edge,
            integrals,
            applications,
            arrivals,
            fired,
            prefix_events,
            prefix_file_digests,
            observer,
        })
    }
}
