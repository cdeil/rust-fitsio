use std::{
    env,
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
    path::PathBuf,
};

fn generate_bindings<'p>(include_paths: impl Iterator<Item = &'p PathBuf>) {
    #[cfg(feature = "with-bindgen")]
    {
        let out_path = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());

        bindgen::builder()
            .header("wrapper.h")
            .block_extern_crate(true)
            .clang_args(include_paths.map(|p| format!("-I{}", p.to_str().unwrap())))
            .opaque_type("fitsfile")
            .opaque_type("FITSfile")
            .rust_target(bindgen::RustTarget::stable(51, 0).unwrap_or_else(|_| unreachable!()))
            .generate()
            .expect("Unable to generate bindings")
            .write_to_file(out_path.join("bindings.rs"))
            .expect("Couldn't write bindings");
    }

    #[cfg(not(feature = "with-bindgen"))]
    {
        let _ = include_paths;
    }
}

#[cfg(feature = "fitsio-src")]
fn main() {
    #[cfg(not(feature = "src-cmake"))]
    use autotools::Config as AutoConfig;
    #[cfg(feature = "src-cmake")]
    use cmake::Config as CMakeConfig;

    println!("cargo:rerun-if-changed=ext/cfitsio");
    println!("cargo:rerun-if-changed=wrapper.h");
    println!("cargo:rerun-if-changed=default-aliases.rs");
    println!("cargo:rerun-if-changed=src");
    let cfitsio_project_dir = PathBuf::from("ext/cfitsio").canonicalize().unwrap();

    // Automake rejects out-of-tree builds if this checkout was previously
    // configured in place. CMake's MSVC build writes a compatibility header
    // into the source directory. Use a clean copy for either case.
    let needs_source_copy = if cfg!(feature = "src-cmake") {
        env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
    } else {
        cfitsio_project_dir.join("config.status").exists()
    };
    let cfitsio_project_dir = if needs_source_copy {
        let copy = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("cfitsio-src");
        if copy.exists() {
            std::fs::remove_dir_all(&copy).expect("Could not remove previous CFITSIO source copy");
        }
        copy_dir(&cfitsio_project_dir, &copy).expect("Could not copy CFITSIO sources");
        copy
    } else {
        cfitsio_project_dir
    };

    // Translate rustc optimisation levels to things a C compiler can
    // understand. I don't know if all C compilers agree here, but it should
    // at least work for gcc.
    let opt_level = match std::env::var("OPT_LEVEL").as_ref().map(|o| o.as_str()) {
        Err(_) => panic!("Something wrong with OPT_LEVEL"),
        // gcc doesn't handle 'z'. Just set it to 's', which also optimises
        // for size.
        Ok("z") => "s",
        Ok(o) => o,
    }
    .to_string();

    let opt_flag = format!("-O{opt_level}");

    #[cfg(not(feature = "src-cmake"))]
    let dst = AutoConfig::new(&cfitsio_project_dir)
        .disable("curl", None)
        .enable("reentrant", None)
        .cflag(opt_flag)
        .cflag("-fPIC")
        .make_target("install-libLTLIBRARIES")
        .make_target("install-includeHEADERS")
        .build();

    #[cfg(feature = "src-cmake")]
    let dst = CMakeConfig::new(&cfitsio_project_dir)
        .define("USE_CURL", "OFF")
        .define("BUILD_SHARED_LIBS", "OFF")
        .define("USE_PTHREADS", "ON")
        .define("CMAKE_INSTALL_LIBDIR", "lib")
        .define("TESTS", "OFF")
        .define("UTILS", "OFF")
        .cflag(opt_flag)
        .build();

    let include_dir = dst.join("include");
    configure_bindings(std::slice::from_ref(&include_dir));

    println!(
        "cargo:rustc-link-search=native={}",
        dst.join("lib").display()
    );
    println!("cargo:rustc-link-lib=static=cfitsio");

    // The bundled CFITSIO archive uses the platform's zlib for gzip.
    pkg_config::Config::new()
        .print_system_libs(true)
        .probe("zlib")
        .expect("Building bundled CFITSIO requires zlib development files");
}

#[cfg(feature = "fitsio-src")]
fn copy_dir(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    const BUILD_PRODUCTS: &[&str] = &[
        "Makefile",
        "config.cache",
        "config.log",
        "config.status",
        "configure.prev",
        "cfitsio.pc",
        "libtool",
        "lib",
        "include",
        ".deps",
        ".libs",
        "autom4te.cache",
    ];
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let is_object = [".o", ".a", ".lo", ".la", ".so", ".dylib"]
            .iter()
            .any(|ext| name.ends_with(ext));
        if is_object || BUILD_PRODUCTS.contains(&name.as_ref()) {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(not(feature = "fitsio-src"))]
fn main() {
    // `msys2` does not report the version of cfitsio correctly, so ignore the version specifier for now.
    let package_name = if cfg!(windows) {
        let msg = "No version specifier available for pkg-config on windows, so the version of cfitsio used when compiling this program is unspecified";
        println!("cargo:warning={msg}");
        "cfitsio"
    } else {
        "cfitsio >= 3.37"
    };
    let mut config = pkg_config::Config::new();
    config.print_system_libs(true);
    config.print_system_cflags(true);
    match config.probe(package_name) {
        Ok(lib) => {
            configure_bindings(&lib.include_paths);
        }
        Err(e) => {
            if let pkg_config::Error::Failure { output, .. } = &e {
                // Handle the case where the user has not installed cfitsio, and thusly it is not on
                // the PKG_CONFIG_PATH
                let stderr = String::from_utf8_lossy(&output.stderr);
                if stderr.contains(
                    format!("{package_name} was not found in the pkg-config search path").as_str(),
                ) {
                    eprintln!(
                        "
    Cannot find {package_name} on the pkg-config search path.  Consider installing the library for your
    system (e.g. through homebrew, apt-get etc.).  Alternatively if it is installed, then add
    the directory that contains `cfitsio.pc` on your PKG_CONFIG_PATH, e.g.:

    PKG_CONFIG_PATH=<blah> cargo build
    "
                    );
                    std::process::exit(output.status.code().unwrap_or(1));
                }
            }
            panic!("Unhandled error: {:?}", e);
        }
    };
}

fn configure_bindings(include_paths: &[PathBuf]) {
    #[cfg(not(feature = "with-bindgen"))]
    detect_hdecompress_abi(include_paths);
    generate_bindings(include_paths.iter());
    generate_aliases_mod_file(include_paths.iter());
}

#[cfg(not(feature = "with-bindgen"))]
fn detect_hdecompress_abi(include_paths: &[PathBuf]) {
    println!("cargo:rustc-check-cfg=cfg(cfitsio_hdecompress, values(\"legacy\", \"bounded\"))");

    let header = match include_paths
        .iter()
        .map(|path| path.join("fitsio.h"))
        .find(|path| path.is_file())
    {
        Some(header) => header,
        None => return,
    };
    #[cfg(not(feature = "fitsio-src"))]
    println!("cargo:rerun-if-changed={}", header.display());
    let header = std::fs::read_to_string(header).expect("Could not read fitsio.h");

    // CFITSIO 4.8 added two buffer lengths to the two raw decompressors.
    // Key off the declarations so a downstream backport also uses the right ABI.
    let arity = |symbol| {
        header
            .split_once(symbol)
            .and_then(|(_, tail)| tail.trim_start().strip_prefix('('))
            .and_then(|tail| tail.split_once(')'))
            .map(|(arguments, _)| arguments.split(',').count())
    };
    match (arity("fits_hdecompress"), arity("fits_hdecompress64")) {
        (Some(7), Some(7)) => println!("cargo:rustc-cfg=cfitsio_hdecompress=\"legacy\""),
        (Some(9), Some(9)) => println!("cargo:rustc-cfg=cfitsio_hdecompress=\"bounded\""),
        _ => {}
    }
}

fn generate_aliases_mod_file<'p>(include_paths: impl Iterator<Item = &'p PathBuf>) {
    let out_dir = env::var("OUT_DIR").expect("set by cargo");

    let mut long_name_header = PathBuf::new();
    let mut long_name_header_found = false;
    for include_path in include_paths {
        long_name_header = include_path.join("longnam.h");
        if long_name_header.exists() {
            long_name_header_found = true;
            break;
        } else {
            long_name_header.clear();
        };
    }

    let out = PathBuf::from(out_dir).join("aliases.rs");
    if long_name_header_found {
        // We've found the fits long names that this library was compiled with,
        // now let's alias them.
        let mut file = BufReader::new(match File::open(&long_name_header) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("There was a problem attempting to read {long_name_header:?}");
                panic!("{}", e);
            }
        });
        let mut buffer = String::new();
        file.read_to_string(&mut buffer).expect("file can be read");

        #[cfg(not(feature = "bindgen"))]
        let mut buffer2 = String::new();

        let mut aliases = Vec::new();
        // fits_open_file is special and has a dirty macro associated with it:
        // #define fits_open_file(A, B, C, D)  ffopentest( CFITSIO_SONAME, A, B, C, D)
        // Include this alias manually.
        aliases.push(("fits_open_file", "ffopen"));

        // These are the other functions to handle carefully.
        let bad_long_names = [
            "fits_open_file",        // Handled above
            "fits_parse_output_url", // Not included in this crate?
        ];

        // There may be functions missing in the crate's provided bindings. Find
        // them and don't allow long names to be provided for them.
        #[cfg(not(feature = "bindgen"))]
        let mut available_short_names = Vec::new();
        #[cfg(not(feature = "bindgen"))]
        {
            #[cfg(target_pointer_width = "64")]
            let filename = "src/bindings_64.rs";
            #[cfg(target_pointer_width = "32")]
            let filename = "src/bindings_32.rs";

            let mut file = BufReader::new(match File::open(filename) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("There was a problem attempting to read {filename:?}");
                    panic!("{}", e);
                }
            });
            file.read_to_string(&mut buffer2).expect("file can be read");
            for line in buffer2.lines() {
                if line.trim_start().starts_with("pub fn ff") {
                    if let Some(fn_name) = line
                        .split_ascii_whitespace()
                        .nth(2)
                        .and_then(|fn_name| fn_name.strip_suffix('('))
                    {
                        available_short_names.push(fn_name);
                    }
                }
            }
        }

        'line: for line in buffer.lines() {
            if line.starts_with("#define") && line.contains("fits_") {
                let mut macro_define_elems = line.split_ascii_whitespace().skip(1);
                if let (Some(long_name), Some(fitsio_name)) =
                    (macro_define_elems.next(), macro_define_elems.next())
                {
                    // Handle any last trickery.
                    if macro_define_elems.count() != 0 {
                        continue;
                    }
                    for bad_long_name in bad_long_names {
                        if long_name.contains(bad_long_name) {
                            continue 'line;
                        }
                    }
                    #[cfg(not(feature = "bindgen"))]
                    if !available_short_names.contains(&fitsio_name) {
                        continue;
                    }

                    aliases.push((long_name, fitsio_name));
                }
            }
        }

        // Now write out these aliases.
        let mut out_file = BufWriter::new(match File::create(&out) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("There was a problem attempting to create a file at {out:?}");
                panic!("{}", e);
            }
        });
        for (long, short) in aliases {
            writeln!(&mut out_file, "pub use crate::{short} as {long};")
                .expect("file can be written");
        }
    } else {
        // The long names include file couldn't be found. Use the pre-filled
        // default aliases file instead.
        // N.B. fitsio.h includes longnam.h, so the following code probably
        // never runs.
        match std::fs::copy("default-aliases.rs", &out) {
            Ok(_) => (),
            Err(e) => {
                eprintln!(
                    "There was a problem attempting to copy from 'default-aliases.rs' to {out:?}"
                );
                panic!("{}", e);
            }
        }
    }
}
