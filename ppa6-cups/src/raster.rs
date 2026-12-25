//! Reader for CUPS raster streams (`application/vnd.cups-raster`).
//!
//! Only the subset this driver asks for in its PPD is supported:
//! chunky, single-channel, 1 or 8 bits per pixel, in the W, SW or K color spaces.

use anyhow::{bail, Context, Result};
use std::io::Read;

/// Size of `cups_page_header2_t`.
const HEADER_SIZE: usize = 1796;

const CSPACE_W: u32 = 0;
const CSPACE_K: u32 = 3;
const CSPACE_SW: u32 = 18;
const ORDER_CHUNKED: u32 = 0;

/// One page of a raster stream, converted to 8-bit grayscale (0 = black, 255 = white).
pub struct Page {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// `cupsInteger0` to `cupsInteger15`, set by the PPD options.
    pub integers: [u32; 16],
}

struct Header {
    width: u32,
    height: u32,
    bits_per_color: u32,
    bits_per_pixel: u32,
    bytes_per_line: u32,
    color_order: u32,
    color_space: u32,
    integers: [u32; 16],
}

pub struct RasterReader<R> {
    reader: R,
    big_endian: bool,
    compressed: bool,
}

impl<R: Read> RasterReader<R> {
    pub fn new(mut reader: R) -> Result<Self> {
        let mut sync = [0u8; 4];
        reader
            .read_exact(&mut sync)
            .context("cannot read raster sync word")?;

        let (big_endian, compressed) = match &sync {
            b"RaSt" | b"RaS3" => (true, false),
            b"tSaR" | b"3SaR" => (false, false),
            b"RaS2" => (true, true),
            b"2SaR" => (false, true),
            _ => bail!("input is not a CUPS raster stream (sync word {sync:02x?})"),
        };

        Ok(Self {
            reader,
            big_endian,
            compressed,
        })
    }

    /// Read the next page, or `None` at the end of the stream.
    pub fn next_page(&mut self) -> Result<Option<Page>> {
        let Some(header) = self.read_header()? else {
            return Ok(None);
        };

        let bpl = header.bytes_per_line as usize;
        let mut data = vec![0u8; bpl * header.height as usize];
        if self.compressed {
            self.read_compressed(&header, &mut data)?;
        } else {
            self.reader
                .read_exact(&mut data)
                .context("truncated raster page")?;
        }

        Ok(Some(Page {
            width: header.width,
            height: header.height,
            pixels: to_gray(&header, &data),
            integers: header.integers,
        }))
    }

    fn read_header(&mut self) -> Result<Option<Header>> {
        let mut buf = [0u8; HEADER_SIZE];
        let mut n = 0;
        while n < buf.len() {
            match self.reader.read(&mut buf[n..])? {
                0 if n == 0 => return Ok(None),
                0 => bail!("truncated raster page header"),
                k => n += k,
            }
        }

        let u32_at = |off: usize| {
            let b: [u8; 4] = buf[off..off + 4].try_into().unwrap();
            if self.big_endian {
                u32::from_be_bytes(b)
            } else {
                u32::from_le_bytes(b)
            }
        };

        let header = Header {
            width: u32_at(372),
            height: u32_at(376),
            bits_per_color: u32_at(384),
            bits_per_pixel: u32_at(388),
            bytes_per_line: u32_at(392),
            color_order: u32_at(396),
            color_space: u32_at(400),
            integers: std::array::from_fn(|i| u32_at(452 + 4 * i)),
        };

        log::debug!(
            "raster page: {}x{}, {} bpc, {} bpp, {} bytes/line, order {}, color space {}",
            header.width,
            header.height,
            header.bits_per_color,
            header.bits_per_pixel,
            header.bytes_per_line,
            header.color_order,
            header.color_space,
        );

        if !matches!(header.color_space, CSPACE_W | CSPACE_SW | CSPACE_K)
            || header.color_order != ORDER_CHUNKED
            || !matches!(header.bits_per_color, 1 | 8)
            || header.bits_per_pixel != header.bits_per_color
        {
            bail!(
                "unsupported raster format (color space {}, order {}, {} bits per color, {} bits per pixel)",
                header.color_space,
                header.color_order,
                header.bits_per_color,
                header.bits_per_pixel,
            );
        }

        if header.width == 0
            || header.bytes_per_line as u64
                != (header.width as u64 * header.bits_per_pixel as u64).div_ceil(8)
        {
            bail!(
                "invalid raster dimensions: width {}, {} bytes per line",
                header.width,
                header.bytes_per_line
            );
        }

        Ok(Some(header))
    }

    fn byte(&mut self) -> Result<u8> {
        let mut b = [0u8];
        self.reader
            .read_exact(&mut b)
            .context("truncated compressed raster data")?;
        Ok(b[0])
    }

    /// Decode the run-length encoding used by version 2 raster streams.
    fn read_compressed(&mut self, header: &Header, out: &mut [u8]) -> Result<()> {
        let bpl = header.bytes_per_line as usize;
        let unit = (header.bits_per_pixel as usize).div_ceil(8);
        let white = if header.color_space == CSPACE_K {
            0x00
        } else {
            0xff
        };
        let mut px = vec![0u8; unit];

        let mut lines = out.chunks_mut(bpl);
        while let Some(line) = lines.next() {
            let repeat = self.byte()? as usize;

            let mut x = 0;
            while x < bpl {
                let n = self.byte()? as usize;
                if n == 128 {
                    // the rest of the line is blank
                    line[x..].fill(white);
                    x = bpl;
                } else if n > 128 {
                    let count = ((257 - n) * unit).min(bpl - x);
                    self.reader
                        .read_exact(&mut line[x..x + count])
                        .context("truncated compressed raster data")?;
                    x += count;
                } else {
                    let count = ((n + 1) * unit).min(bpl - x);
                    self.reader
                        .read_exact(&mut px)
                        .context("truncated compressed raster data")?;
                    for chunk in line[x..x + count].chunks_mut(unit) {
                        chunk.copy_from_slice(&px[..chunk.len()]);
                    }
                    x += count;
                }
            }

            for _ in 0..repeat {
                let Some(next) = lines.next() else { break };
                next.copy_from_slice(line);
            }
        }

        Ok(())
    }
}

fn to_gray(header: &Header, data: &[u8]) -> Vec<u8> {
    let width = header.width as usize;
    let bpl = header.bytes_per_line as usize;
    let ink_is_one = header.color_space == CSPACE_K;

    data.chunks(bpl)
        .flat_map(|line| {
            (0..width).map(move |x| match header.bits_per_color {
                8 if ink_is_one => 255 - line[x],
                8 => line[x],
                _ => {
                    let bit = line[x / 8] & (0x80 >> (x % 8)) != 0;
                    if bit == ink_is_one {
                        0x00
                    } else {
                        0xff
                    }
                }
            })
        })
        .collect()
}
