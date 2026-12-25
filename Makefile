PREFIX = /usr/local
CUPS_BACKENDDIR = /usr/lib/cups/backend
CUPS_PPDDIR = /usr/share/ppd/ppa6
UDEVDIR = /etc/udev/rules.d

SRC != find ppa6 ppa6-print ppa6-cups -name '*.rs'

all: bin/ppa6-print bin/ppa6-cups

clean:
	rm -rf target
	rm -f ppa6-print

install: bin/ppa6-print
	mkdir -p ${DESTDIR}${PREFIX}/bin
	cp -f bin/ppa6-print ${DESTDIR}${PREFIX}/bin/

# The backend must be owned by root and not world-writable, or CUPS refuses to run it.
# Mode 0755 makes CUPS run it as the unprivileged lp user.
install-cups: bin/ppa6-cups
	mkdir -p ${DESTDIR}${CUPS_BACKENDDIR} ${DESTDIR}${CUPS_PPDDIR}
	install -m 0755 bin/ppa6-cups ${DESTDIR}${CUPS_BACKENDDIR}/ppa6
	install -m 0644 ppa6-cups/ppa6.ppd ${DESTDIR}${CUPS_PPDDIR}/ppa6.ppd

install-udev:
	mkdir -p ${DESTDIR}${UDEVDIR}
	install -m 0644 etc/80-ppa6.rules ${DESTDIR}${UDEVDIR}/80-ppa6.rules

uninstall-cups:
	rm -f ${DESTDIR}${CUPS_BACKENDDIR}/ppa6
	rm -rf ${DESTDIR}${CUPS_PPDDIR}

bin/ppa6-print: ${SRC}
	mkdir -p bin
	cargo build --release -p ppa6-print
	cp -f target/release/ppa6-print bin/

bin/ppa6-cups: ${SRC}
	mkdir -p bin
	cargo build --release -p ppa6-cups
	cp -f target/release/ppa6 bin/ppa6-cups

.PHONY: all clean install install-cups install-udev uninstall-cups
