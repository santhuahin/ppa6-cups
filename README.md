# ppa6

Linux drivers and tools for the **PeriPage A6** thermal printer (USB ID `09c5:0200`).

This is a fork of [realchonk/ppa6](https://github.com/realchonk/ppa6) by Benjamin Stürz
(ISC license) that adds a CUPS driver, so any program can print to the A6 through
the normal system print dialog.

| Directory     | What it is                                                                 |
|---------------|----------------------------------------------------------------------------|
| `ppa6/`       | Rust library that speaks the printer's protocol over USB (libusb) or a device file. |
| `ppa6-print/` | Command-line tool: print an image or text file directly.                   |
| `ppa6-cups/`  | CUPS backend (`ppa6`) and PPD, for printing from any application.         |
| `etc/`        | udev rule giving the printer the right permissions.                        |

## Requirements

- Rust (cargo) to build.
- libusb 1.0 (`libusb-1.0-0` on Debian/Ubuntu).
- For the CUPS driver: CUPS and cups-filters (installed by default on most desktops).

## Building

```sh
make            # builds bin/ppa6-print and bin/ppa6-cups
```

## Installing

```sh
sudo make install        # ppa6-print into /usr/local/bin
sudo make install-udev   # printer permissions (see below)
sudo make install-cups   # CUPS backend + PPD
sudo udevadm control --reload && sudo udevadm trigger
```

Unplug and replug the printer after installing the udev rule.

The udev rule (`etc/80-ppa6.rules`) gives the printer's USB device to the `lp` group,
which CUPS uses to run the backend, and grants access to whoever is logged in at the
machine, so `ppa6-print` works without root. If you use `ppa6-print` over SSH,
add yourself to the `lp` group instead.

| File                                 | Installed to                          |
|--------------------------------------|---------------------------------------|
| `bin/ppa6-print`                     | `/usr/local/bin/ppa6-print`           |
| `bin/ppa6-cups`                      | `/usr/lib/cups/backend/ppa6`          |
| `ppa6-cups/ppa6.ppd`                 | `/usr/share/ppd/ppa6/ppa6.ppd`        |
| `etc/80-ppa6.rules`                  | `/etc/udev/rules.d/80-ppa6.rules`     |

The install directories can be overridden, e.g. `make install-cups CUPS_BACKENDDIR=...`.

## Setting up the printer in CUPS

With the printer plugged in, check that the backend finds it:

```sh
sudo /usr/sbin/lpinfo -v | grep ppa6
# direct ppa6:/usb
```

Then create a print queue:

```sh
sudo lpadmin -p PeriPage-A6 -D "PeriPage A6" -E \
    -v ppa6:/usb -P /usr/share/ppd/ppa6/ppa6.ppd \
    -o printer-is-shared=false
```

Or use your desktop's printer settings / the CUPS web UI (<http://localhost:631>):
add a printer, choose **"PeriPage A6 (USB)"**, and pick the **"PeriPage A6, ppa6 driver"** model.

To switch an existing queue (for example one created with the "Generic Text-Only"
driver, which does not work with this printer) to this driver:

```sh
sudo lpadmin -p <queue-name> -E -v ppa6:/usb -P /usr/share/ppd/ppa6/ppa6.ppd
```

Test it:

```sh
lp -d PeriPage-A6 /usr/share/cups/data/testprint      # or any PDF, image or text file
```

### Device URIs

| URI                   | Meaning                                                            |
|-----------------------|--------------------------------------------------------------------|
| `ppa6:/usb`           | The first PeriPage A6 found on USB (via libusb). Use this normally. |
| `ppa6:/dev/usb/lp0`   | A device file, e.g. when the kernel `usblp` driver owns the printer. |

If no printer is connected when a job arrives, the backend waits for one to be plugged in,
like CUPS's own USB backend.

## Printing from applications

The printer's paper is a 58 mm roll, of which 48 mm (384 dots at 203 dpi) is printable.
The driver's paper sizes are therefore 48 mm wide:

| Paper size                 | Use for                         |
|----------------------------|---------------------------------|
| 48 x 50 mm (58 mm roll)    | labels, short notes             |
| 48 x 100 mm (58 mm roll)   | default                         |
| 48 x 150 / 200 / 297 mm    | longer documents                |
| 48 mm continuous roll      | content-length printing, see below |
| Custom                     | any length, e.g. `-o media=Custom.48x120mm` |

**Choose one of these paper sizes in the application** (and small margins) for readable output.
A document laid out for A4 or Letter still prints, but is shrunk to 48 mm wide,
so normal-sized text becomes too small to read.

With *Skip Blank Space at End of Page* on (the default), empty space at the bottom of each
page is not printed, so a short note on a 297 mm page uses only as much paper as it needs.

### Continuous roll

To print like a receipt printer, using exactly as much paper as the content needs,
with no gaps between pages, choose the **48 mm continuous roll** paper size and turn on
**Skip Blank Space at Top of Page**:

```sh
lp -d PeriPage-A6 -o media=w136h2835 -o PPA6TrimTop=True notes.txt
```

The roll size is a 1 m long page; the blank part below the content is not printed.
Applications lay out up to 1 m per page; anything longer continues on the next page,
which with both trim options on prints straight after the first with no gap.
For longer single pages use a custom size, up to 5 m: `-o media=Custom.48x2000mm`.

To make this the printer's normal behaviour:

```sh
sudo lpadmin -p PeriPage-A6 -o PageSize-default=w136h2835 -o PPA6TrimTop-default=True
```

Some applications have their own page setup that ignores the printer default; pick the
roll size there too.

### Driver options

Set these in the print dialog, in the CUPS web UI, or with `lp -o` / `lpoptions -p <queue> -o`:

| Option              | Values                                         | Default          |
|---------------------|------------------------------------------------|------------------|
| `PPA6Concentration` | `PrinterDefault`, `Light`, `Normal`, `Dark`    | `PrinterDefault` |
| `PPA6Feed`          | `None`, `10mm`, `15mm`, `20mm`, `25mm`, `30mm`, `40mm`, `50mm` | `15mm` |
| `PPA6Trim`          | `True`, `False` (skip blank space at the end of each page) | `True` |
| `PPA6TrimTop`       | `True`, `False` (skip blank space at the top of each page) | `False` |
| `PPA6Shading`       | `Dither` (photos, graphics), `Threshold` (sharp text) | `Dither`  |

`PPA6Feed` is how far the paper is pushed out after the job, so the last printed line
clears the tear bar. If the end of your prints still gets torn off, pick a larger value
and make it the queue's default (see *Changing the defaults* below).

`PPA6Concentration` maps to the printer's concentration levels 0, 1 and 2;
`PrinterDefault` leaves the printer's current setting unchanged.

Example:

```sh
lp -d PeriPage-A6 -o media=Custom.48x80mm -o PPA6Shading=Threshold -o PPA6Feed=30mm receipt.pdf
```

### Changing the defaults

```sh
sudo lpadmin -p PeriPage-A6 -o PPA6Feed-default=30mm     # for everyone
lpoptions -p PeriPage-A6 -o PPA6Feed=30mm                # just for you
```

## How the CUPS driver works

```
application ──PDF──▶ cups-filters (pdftopdf, gstoraster)
            ──CUPS raster, 384 dots wide, 8-bit gray, 203 dpi──▶ ppa6 backend
            ──USB──▶ printer
```

1. The PPD (`ppa6-cups/ppa6.ppd`) tells CUPS to render every job to 8-bit grayscale
   CUPS raster at 203 dpi (`*cupsFilter: "application/vnd.cups-raster 0 -"`
   means the backend takes raster directly; there is no separate filter program).
2. The driver options are passed to the backend inside the raster page header,
   in `cupsInteger0` to `cupsInteger3` (documented at the top of the PPD).
3. The backend (`ppa6-cups/src/main.rs`) resets the printer, applies the concentration,
   then for each page: scales it to 384 dots if needed, dithers or thresholds it to
   1-bit, drops trailing blank rows, and prints it in 24-row chunks with short pauses
   (so the print head does not overheat). Finally it feeds paper out.
4. `ppa6-cups/src/raster.rs` reads CUPS raster versions 1, 2 (compressed) and 3,
   in 1-bit or 8-bit gray.

Messages go to stderr with CUPS prefixes (`INFO:`, `ERROR:`, ...), so they appear as
the printer's status in print dialogs and in the CUPS error log.

## Troubleshooting

- **See what happened:** `sudo cupsctl --debug-logging`, print again, then read
  `/var/log/cups/error_log`. Turn it off again with `sudo cupsctl --no-debug-logging`.
- **"cannot open the printer over USB":** the udev rule is not installed or the printer
  was not replugged since. `ls -l /dev/bus/usb/*/*` should show the printer's node as
  group `lp` with `rw` for the group.
- **Printer not offered in "Add Printer":** check `ls -l /usr/lib/cups/backend/ppa6`.
  It must be owned by root and not group- or world-writable, or CUPS ignores it.
- **Faint print:** try `PPA6Concentration=Dark`, and charge the printer; the backend logs
  a warning when the battery is below 10%.
- **Text looks speckled:** use `PPA6Shading=Threshold`.

### Testing without a printer

The backend can write the printer's byte stream to a file instead of USB:

```sh
cupsfilter -p ppa6-cups/ppa6.ppd -m application/vnd.cups-raster doc.pdf > doc.ras
touch out.bin
DEVICE_URI=ppa6:$PWD/out.bin target/release/ppa6 1 "$USER" test 1 "" doc.ras
```

## Using `ppa6-print`

```sh
ppa6-print picture.png           # print an image (dithered to black and white)
ppa6-print -t notes.txt          # render and print a text file
echo hello | ppa6-print -t -     # read from stdin
ppa6-print -s picture.png        # preview instead of printing
ppa6-print --help                # all options
```

## Uninstalling

```sh
sudo lpadmin -x PeriPage-A6
sudo make uninstall-cups
sudo rm /usr/local/bin/ppa6-print /etc/udev/rules.d/80-ppa6.rules
```

## License

ISC, as the upstream project. Original code by Benjamin Stürz.
