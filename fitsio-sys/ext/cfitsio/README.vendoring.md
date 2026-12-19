# Bundled CFITSIO

This directory contains library sources and build files from NASA HEASARC's
[CFITSIO 4.8.0 release](https://heasarc.gsfc.nasa.gov/FTP/software/fitsio/c/cfitsio-4.8.0.tar.gz).
The corresponding [upstream commit](https://github.com/HEASARC/cfitsio/tree/5961dc87aafd12d8a19ff4859f929c534f6f9300)
is tagged `cfitsio-4.8.0`.

Cargo builds the C library in its output directory. Both build systems use
the platform's zlib and enable thread safety. The Rust package excludes the
upstream test suite, sample FITS files, and user manuals. Run the CFITSIO
test suite from the complete upstream archive.

The CFITSIO notice is in [licenses/License.txt](licenses/License.txt).
