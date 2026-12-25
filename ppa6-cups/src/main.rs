//! CUPS backend for PeriPage A6 printers.
//!
//! CUPS renders each job to grayscale raster using `ppa6.ppd`,
//! and this backend converts it to the printer's format and sends it over USB.
//! See `backend(7)` for the interface between CUPS and backends.

mod raster;

use anyhow::{Context, Result};
use image::{
    imageops::{dither, ColorMap, FilterType},
    DynamicImage, GrayImage, Luma,
};
use ppa6::{FileBackend, Printer, UsbBackend};
use raster::{Page, RasterReader};
use std::{
    env,
    fs::File,
    io::{self, BufReader, Read},
    path::Path,
    process::ExitCode,
    thread,
    time::Duration,
};

/// Printable width in dots.
const WIDTH: u32 = 384;

// Exit codes, see backend(7).
const CUPS_BACKEND_OK: u8 = 0;
const CUPS_BACKEND_FAILED: u8 = 1;

// Meaning of the cupsInteger values set by the options in `ppa6.ppd`.
/// 0 = leave the printer's setting alone, otherwise the concentration plus one.
const OPT_CONCENTRATION: usize = 0;
/// Rows of paper to feed after the job.
const OPT_FEED: usize = 1;
/// 1 = don't print blank rows at the end of each page.
const OPT_TRIM: usize = 2;
/// 0 = dither, 1 = hard threshold.
const OPT_THRESHOLD: usize = 3;
/// 1 = don't print blank rows at the start of each page.
const OPT_TRIM_TOP: usize = 4;

/// Maps log records to CUPS message prefixes on stderr.
/// Informational messages from the `ppa6` library are demoted to debug,
/// because CUPS shows INFO messages to the user as the printer state.
struct CupsLogger;

impl log::Log for CupsLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Debug
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }

        let ours = record.target().starts_with(module_path!());
        let prefix = match record.level() {
            log::Level::Error => "ERROR",
            log::Level::Warn => "WARNING",
            log::Level::Info if ours => "INFO",
            _ => "DEBUG",
        };
        eprintln!("{prefix}: {}", record.args());
    }

    fn flush(&self) {}
}

struct BlackWhiteMap(u8);

impl ColorMap for BlackWhiteMap {
    type Color = Luma<u8>;

    fn index_of(&self, color: &Self::Color) -> usize {
        if color.0[0] >= self.0 {
            1
        } else {
            0
        }
    }

    fn map_color(&self, color: &mut Self::Color) {
        let idx = self.index_of(color);
        *color = self.lookup(idx).unwrap();
    }

    fn lookup(&self, index: usize) -> Option<Self::Color> {
        match index {
            0 => Some(Luma([0x00])),
            1 => Some(Luma([0xff])),
            _ => None,
        }
    }

    fn has_lookup(&self) -> bool {
        true
    }
}

/// Settings collected while printing a job.
#[derive(Default)]
struct Job {
    pages: usize,
    configured: bool,
    feed: u32,
}

fn main() -> ExitCode {
    log::set_logger(&CupsLogger).unwrap();
    log::set_max_level(log::LevelFilter::Debug);

    let args: Vec<String> = env::args().collect();
    match args.len() {
        1 => {
            discover();
            ExitCode::from(CUPS_BACKEND_OK)
        }
        6 | 7 => match run(&args) {
            Ok(()) => ExitCode::from(CUPS_BACKEND_OK),
            Err(e) => {
                log::error!("{e:#}");
                ExitCode::from(CUPS_BACKEND_FAILED)
            }
        },
        _ => {
            eprintln!("Usage: {} job-id user title copies options [file]", args[0]);
            ExitCode::from(CUPS_BACKEND_FAILED)
        }
    }
}

/// List devices for `lpinfo -v` and the "Add Printer" dialogs.
fn discover() {
    let found = UsbBackend::list()
        .map(|devs| !devs.is_empty())
        .unwrap_or(false);
    if found {
        println!(r#"direct ppa6:/usb "PeriPage A6" "PeriPage A6 (USB)" "MFG:PeriPage;MDL:A6;" """#);
    } else {
        println!(r#"direct ppa6 "Unknown" "PeriPage A6 (ppa6)""#);
    }
}

fn run(args: &[String]) -> Result<()> {
    let uri = env::var("DEVICE_URI").unwrap_or_else(|_| args[0].clone());
    let file = args.get(6);
    // Copies are only ours to make when we are given a file, see backend(7).
    let copies: usize = match file {
        Some(_) => args[4].parse().context("invalid number of copies")?,
        None => 1,
    };

    let mut printer = connect(&uri)?;
    printer.reset().context("cannot reset printer")?;

    match printer.get_battery() {
        Ok(b) if b < 10 => log::warn!("Printer battery is low ({b}%)"),
        Ok(b) => log::debug!("Battery: {b}%"),
        Err(e) => log::debug!("cannot read battery level: {e:#}"),
    }

    let mut job = Job::default();
    for _ in 0..copies {
        let input: Box<dyn Read> = match file {
            Some(path) => {
                Box::new(File::open(path).with_context(|| format!("cannot open {path}"))?)
            }
            None => Box::new(io::stdin().lock()),
        };
        print_raster(&mut printer, BufReader::new(input), &mut job)?;
    }

    // The printer feeds at most 255 rows per command.
    let mut feed = job.feed;
    while feed > 0 {
        let n = feed.min(255);
        printer.push(n as u8).context("cannot feed paper")?;
        feed -= n;
    }

    log::info!("Printed {} page(s)", job.pages);
    Ok(())
}

/// Open the printer named by the device URI:
/// `ppa6:/usb` for the first PeriPage A6 on USB, or `ppa6:/path/to/device` for a device file.
fn connect(uri: &str) -> Result<Printer> {
    let path = uri
        .strip_prefix("ppa6:")
        .with_context(|| format!("unsupported device URI: {uri}"))?;

    match path {
        "" | "/usb" | "//usb" => Ok(Printer::new(open_usb()?)),
        path => {
            let backend = FileBackend::open(Path::new(path))
                .with_context(|| format!("cannot open device file {path}"))?;
            Ok(Printer::new(backend))
        }
    }
}

/// Wait for a printer to be plugged in, like CUPS's own usb backend does.
fn open_usb() -> Result<UsbBackend> {
    let mut waiting = false;
    loop {
        let devs = UsbBackend::list().context("cannot list USB devices")?;
        if let Some(dev) = devs.first() {
            if waiting {
                eprintln!("STATE: -offline-report");
            }
            return UsbBackend::open(dev).context(
                "cannot open the printer over USB; is the udev rule installed and was the printer replugged afterwards?",
            );
        }

        if !waiting {
            log::info!("Waiting for printer to be connected...");
            eprintln!("STATE: +offline-report");
            waiting = true;
        }
        thread::sleep(Duration::from_secs(5));
    }
}

fn print_raster(printer: &mut Printer, input: impl Read, job: &mut Job) -> Result<()> {
    let mut raster = RasterReader::new(input)?;

    while let Some(page) = raster.next_page()? {
        job.pages += 1;

        if !job.configured {
            let c = page.integers[OPT_CONCENTRATION];
            if c > 0 {
                log::debug!("setting concentration to {}", c - 1);
                printer.set_concentration((c - 1) as u8)?;
            }
            job.configured = true;
        }
        job.feed = page.integers[OPT_FEED];

        let pixels = render(page);
        if pixels.is_empty() {
            log::debug!("page {} is blank, skipping", job.pages);
            continue;
        }

        log::info!("Printing page {}", job.pages);
        printer
            .print_image_chunked(&pixels, WIDTH as u16)
            .with_context(|| format!("cannot print page {}", job.pages))?;
    }

    Ok(())
}

/// Convert a page to the printer's 1-bit format (1 = black, MSB = leftmost dot).
fn render(page: Page) -> Vec<u8> {
    let trim = page.integers[OPT_TRIM] != 0;
    let trim_top = page.integers[OPT_TRIM_TOP] != 0;
    let threshold = page.integers[OPT_THRESHOLD] != 0;

    let mut img = GrayImage::from_raw(page.width, page.height, page.pixels)
        .expect("raster page size mismatch");

    if img.width() != WIDTH {
        // the page is wider or narrower than the paper, scale it to fit
        let h = (img.height() as f32 * WIDTH as f32 / img.width() as f32).round() as u32;
        img = DynamicImage::ImageLuma8(img)
            .resize_exact(WIDTH, h.max(1), FilterType::Triangle)
            .into_luma8();
    }

    if !threshold {
        dither(&mut img, &BlackWhiteMap(0x80));
    }

    let mut pixels: Vec<u8> = img
        .as_raw()
        .chunks(8)
        .map(|chunk| {
            chunk.iter().enumerate().fold(
                0u8,
                |acc, (i, &c)| {
                    if c < 0x80 {
                        acc | (0x80 >> i)
                    } else {
                        acc
                    }
                },
            )
        })
        .collect();

    let row = WIDTH as usize / 8;
    if trim {
        let rows = pixels
            .chunks(row)
            .rposition(|r| r.iter().any(|&b| b != 0))
            .map_or(0, |last| last + 1);
        pixels.truncate(rows * row);
    }

    if trim_top {
        let rows = pixels
            .chunks(row)
            .position(|r| r.iter().any(|&b| b != 0))
            .unwrap_or(pixels.len() / row);
        pixels.drain(..rows * row);
    }

    pixels
}
