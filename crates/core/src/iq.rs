//! float32 인터리브 IQ 스트리밍 읽기.
//!
//! 파일 전체를 메모리에 올리지 않고 고정 크기 청크로 읽는다.
//! mmap 대 버퍼 읽기는 측정 후 결정한다(ADR-0004). 지금은 버퍼 읽기다.

use num_complex::Complex32;
use std::io::{self, Read};

/// 복소 샘플 하나 = I(f32 LE) + Q(f32 LE) = 8바이트.
pub const BYTES_PER_SAMPLE: usize = 8;

pub struct IqReader<R: Read> {
    inner: R,
    bytes: Vec<u8>,
    /// 이전 읽기에서 남은, 샘플 하나를 채우지 못한 바이트 수.
    tail: usize,
    total_samples: u64,
}

impl<R: Read> IqReader<R> {
    pub fn new(inner: R, chunk_samples: usize) -> Self {
        assert!(chunk_samples > 0, "chunk_samples must be > 0");
        Self {
            inner,
            bytes: vec![0u8; chunk_samples * BYTES_PER_SAMPLE],
            tail: 0,
            total_samples: 0,
        }
    }

    /// 다음 청크를 `out` 에 채운다(기존 내용은 지운다). 읽은 샘플 수를 돌려주며 0 이면 끝이다.
    /// 파일 끝에 샘플 하나를 채우지 못하는 바이트가 남으면 오류로 본다.
    pub fn read_chunk(&mut self, out: &mut Vec<Complex32>) -> io::Result<usize> {
        out.clear();
        let mut filled = self.tail;
        while filled < self.bytes.len() {
            match self.inner.read(&mut self.bytes[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        let whole = filled / BYTES_PER_SAMPLE * BYTES_PER_SAMPLE;
        if whole == 0 {
            if filled != 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    format!("trailing {filled} bytes do not form a complete IQ sample"),
                ));
            }
            return Ok(0);
        }
        out.reserve(whole / BYTES_PER_SAMPLE);
        for s in self.bytes[..whole].as_chunks::<BYTES_PER_SAMPLE>().0 {
            let i = f32::from_le_bytes([s[0], s[1], s[2], s[3]]);
            let q = f32::from_le_bytes([s[4], s[5], s[6], s[7]]);
            out.push(Complex32::new(i, q));
        }
        // 남은 조각은 버퍼 앞으로 옮겨 다음 읽기에 이어 붙인다.
        self.bytes.copy_within(whole..filled, 0);
        self.tail = filled - whole;
        let n = whole / BYTES_PER_SAMPLE;
        self.total_samples += n as u64;
        Ok(n)
    }

    pub fn total_samples(&self) -> u64 {
        self.total_samples
    }
}

/// 테스트·합성용: 복소 샘플을 인터리브 f32 LE 바이트로 쓴다.
pub fn write_interleaved<W: io::Write>(w: &mut W, samples: &[Complex32]) -> io::Result<()> {
    let mut buf = Vec::with_capacity(samples.len() * BYTES_PER_SAMPLE);
    for s in samples {
        buf.extend_from_slice(&s.re.to_le_bytes());
        buf.extend_from_slice(&s.im.to_le_bytes());
    }
    w.write_all(&buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 한 번에 몇 바이트씩만 돌려주는 리더: 샘플 경계가 잘리는 경우를 검증한다.
    struct Trickle<'a> {
        data: &'a [u8],
        step: usize,
    }
    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = self.step.min(buf.len()).min(self.data.len());
            buf[..n].copy_from_slice(&self.data[..n]);
            self.data = &self.data[n..];
            Ok(n)
        }
    }

    fn samples(n: usize) -> Vec<Complex32> {
        (0..n)
            .map(|k| Complex32::new(k as f32, -(k as f32) * 0.5))
            .collect()
    }

    #[test]
    fn roundtrip_with_odd_read_sizes() {
        let src = samples(1000);
        let mut bytes = Vec::new();
        write_interleaved(&mut bytes, &src).unwrap();
        for step in [1, 3, 7, 8, 13, 4096] {
            let mut r = IqReader::new(Trickle { data: &bytes, step }, 37);
            let mut got = Vec::new();
            let mut chunk = Vec::new();
            while r.read_chunk(&mut chunk).unwrap() > 0 {
                got.extend_from_slice(&chunk);
            }
            assert_eq!(got, src, "step={step}");
            assert_eq!(r.total_samples(), 1000);
        }
    }

    #[test]
    fn truncated_sample_is_an_error() {
        let mut bytes = Vec::new();
        write_interleaved(&mut bytes, &samples(4)).unwrap();
        bytes.truncate(bytes.len() - 3);
        let mut r = IqReader::new(&bytes[..], 16);
        let mut chunk = Vec::new();
        assert_eq!(r.read_chunk(&mut chunk).unwrap(), 3);
        assert!(r.read_chunk(&mut chunk).is_err());
    }
}
