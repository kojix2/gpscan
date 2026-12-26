use flate2::read::GzDecoder;
use gpscan::platform::MetadataExtOps;
use predicates::prelude::*;
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use tempfile::TempDir;

#[cfg(not(target_os = "windows"))]
fn create_file_symlink(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> std::io::Result<()> {
    std::os::unix::fs::symlink(src, dst)
}

#[cfg(target_os = "windows")]
fn create_file_symlink(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(src, dst)
}

#[cfg(not(target_os = "windows"))]
fn create_dir_symlink(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> std::io::Result<()> {
    std::os::unix::fs::symlink(src, dst)
}

#[cfg(target_os = "windows")]
fn create_dir_symlink(src: impl AsRef<Path>, dst: impl AsRef<Path>) -> std::io::Result<()> {
    std::os::windows::fs::symlink_dir(src, dst)
}

/// Helper function to create a test directory structure
fn create_test_directory(name: &str) -> TempDir {
    let temp_dir = TempDir::with_prefix(name).expect("Failed to create temp dir");
    let dir_path = temp_dir.path();

    // Create a non-empty file with sample content
    let mut file1 = File::create(dir_path.join("file1.txt")).expect("Failed to create file1");
    writeln!(file1, "This is a test file.").expect("Failed to write to file1");

    // Create an empty file
    File::create(dir_path.join("empty_file.txt")).expect("Failed to create empty_file");

    // Create a subdirectory
    fs::create_dir(dir_path.join("subdir")).expect("Failed to create subdir");

    // Create a non-empty file inside the subdirectory
    let mut file2 =
        File::create(dir_path.join("subdir").join("file2.txt")).expect("Failed to create file2");
    writeln!(file2, "This is another test file.").expect("Failed to write to file2");

    // Create an empty directory
    fs::create_dir(dir_path.join("empty_dir")).expect("Failed to create empty_dir");

    // Create symbolic links
    create_file_symlink(
        dir_path.join("file1.txt"),
        dir_path.join("symlink_to_file1"),
    )
    .expect("Failed to create symlink to file1");
    create_dir_symlink(dir_path.join("subdir"), dir_path.join("symlink_to_subdir"))
        .expect("Failed to create symlink to subdir");

    // Create a hard link inside the subdirectory
    std::fs::hard_link(
        dir_path.join("subdir").join("file2.txt"),
        dir_path.join("subdir").join("hardlink_to_file2"),
    )
    .expect("Failed to create hard link to file2");

    temp_dir
}

/// Helper function to create a simple test directory for compression tests
fn create_simple_test_directory(name: &str, content1: &str, content2: &str) -> TempDir {
    let temp_dir = TempDir::with_prefix(name).expect("Failed to create temp dir");
    let dir_path = temp_dir.path();

    // Create a sample file
    let mut file1 = File::create(dir_path.join("file1.txt")).expect("Failed to create file1");
    writeln!(file1, "{}", content1).expect("Failed to write to file1");

    // Create a subdirectory with a file
    fs::create_dir(dir_path.join("subdir")).expect("Failed to create subdir");
    let mut file2 =
        File::create(dir_path.join("subdir").join("file2.txt")).expect("Failed to create file2");
    writeln!(file2, "{}", content2).expect("Failed to write to file2");

    temp_dir
}

/// Helper function to run gpscan command with arguments
fn run_gpscan(dir_path: &Path, args: &[&str]) -> String {
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap());
    for arg in args {
        cmd.arg(arg);
    }
    let stdout = cmd.assert().success().get_output().stdout.clone();
    String::from_utf8_lossy(&stdout).to_string()
}

/// Helper function to verify XML structure
fn assert_xml_structure(xml_content: &str) {
    assert!(
        predicate::str::starts_with(
            r#"<?xml version="1.1" encoding="UTF-8"?>
<GrandPerspectiveScanDump"#
        )
        .eval(xml_content),
        "XML does not start with correct declaration"
    );
    assert!(
        predicate::str::ends_with("</GrandPerspectiveScanDump>").eval(xml_content.trim_end()),
        "XML does not end with </GrandPerspectiveScanDump>"
    );
    assert_valid_gpscan_xml(xml_content);
}

/// Parse the complete document and validate the GrandPerspective structure used by gpscan.
fn assert_valid_gpscan_xml(xml_content: &str) {
    let mut reader = Reader::from_str(xml_content);
    let mut stack: Vec<String> = Vec::new();
    let mut declaration_count = 0;
    let mut root_count = 0;
    let mut scan_info_count = 0;
    let mut folder_count = 0;

    loop {
        match reader
            .read_event()
            .expect("Generated output must be well-formed XML")
        {
            Event::Decl(_) => declaration_count += 1,
            Event::Start(event) => {
                let name = event.name().as_ref().to_owned();
                match name.as_str() {
                    "GrandPerspectiveScanDump" => {
                        root_count += 1;
                        assert!(stack.is_empty(), "The root element must be outermost");
                        assert_attributes(&event, &["appVersion", "formatVersion"]);
                        assert_eq!(attribute_value(&event, "appVersion"), "4");
                        assert_eq!(attribute_value(&event, "formatVersion"), "7");
                    }
                    "ScanInfo" => {
                        scan_info_count += 1;
                        assert_eq!(
                            stack.last().map(String::as_str),
                            Some("GrandPerspectiveScanDump")
                        );
                        assert_attributes(
                            &event,
                            &[
                                "volumePath",
                                "volumeSize",
                                "freeSpace",
                                "scanTime",
                                "fileSizeMeasure",
                            ],
                        );
                        attribute_value(&event, "volumeSize")
                            .parse::<u64>()
                            .expect("volumeSize must be an unsigned integer");
                        attribute_value(&event, "freeSpace")
                            .parse::<u64>()
                            .expect("freeSpace must be an unsigned integer");
                        assert_timestamp_attribute(&event, "scanTime");
                        assert!(matches!(
                            attribute_value(&event, "fileSizeMeasure").as_str(),
                            "physical" | "logical"
                        ));
                    }
                    "Folder" => {
                        folder_count += 1;
                        assert!(stack.last().is_some_and(|parent| {
                            matches!(parent.as_str(), "ScanInfo" | "Folder")
                        }));
                        assert_attributes(&event, &["name", "created", "modified", "accessed"]);
                        assert!(!attribute_value(&event, "name").is_empty());
                        assert_timestamp_attributes(&event);
                    }
                    _ => panic!("Unexpected XML element: {}", name),
                }
                stack.push(name);
            }
            Event::Empty(event) => {
                assert_eq!(event.name().as_ref(), "File");
                assert_eq!(stack.last().map(String::as_str), Some("Folder"));
                assert_attributes(&event, &["name", "size", "created", "modified", "accessed"]);
                assert!(!attribute_value(&event, "name").is_empty());
                attribute_value(&event, "size")
                    .parse::<u64>()
                    .expect("File size must be an unsigned integer");
                assert_timestamp_attributes(&event);
            }
            Event::End(event) => {
                let expected = stack.pop().expect("Unexpected closing XML element");
                assert_eq!(event.name().as_ref(), expected);
            }
            Event::Text(event) => assert!(event.as_ref().bytes().all(|b| b.is_ascii_whitespace())),
            Event::Eof => break,
            Event::Comment(_)
            | Event::CData(_)
            | Event::PI(_)
            | Event::DocType(_)
            | Event::GeneralRef(_) => panic!("Generated XML contains an unsupported node"),
        }
    }

    assert!(stack.is_empty(), "XML contains unclosed elements");
    assert_eq!(declaration_count, 1);
    assert_eq!(root_count, 1);
    assert_eq!(scan_info_count, 1);
    assert!(folder_count >= 1);
}

fn assert_attributes(event: &BytesStart<'_>, required: &[&str]) {
    for name in required {
        assert!(
            event
                .attributes()
                .map(|attribute| attribute.expect("Invalid XML attribute"))
                .any(|attribute| attribute.key.as_ref() == *name),
            "{} is missing attribute {}",
            event.name().as_ref(),
            name
        );
    }
}

fn attribute_value(event: &BytesStart<'_>, name: &str) -> String {
    event
        .attributes()
        .map(|attribute| attribute.expect("Invalid XML attribute"))
        .find(|attribute| attribute.key.as_ref() == name)
        .map(|attribute| attribute.value.as_ref().to_owned())
        .unwrap_or_else(|| panic!("Missing XML attribute: {name}"))
}

fn assert_timestamp_attribute(event: &BytesStart<'_>, name: &str) {
    let value = attribute_value(event, name);
    let timestamp = value
        .parse::<jiff::Timestamp>()
        .unwrap_or_else(|_| panic!("Invalid {name} timestamp: {value}"));
    assert_eq!(
        value,
        format!("{timestamp:.0}"),
        "{name} must use UTC and whole seconds"
    );
}

fn assert_timestamp_attributes(event: &BytesStart<'_>) {
    for name in ["created", "modified", "accessed"] {
        assert_timestamp_attribute(event, name);
    }
}

fn file_size_in_xml(xml_content: &str, filename: &str) -> Option<u64> {
    let mut reader = Reader::from_str(xml_content);
    loop {
        match reader.read_event().expect("Generated output must parse") {
            Event::Empty(event)
                if event.name().as_ref() == "File"
                    && attribute_value(&event, "name") == filename =>
            {
                return Some(
                    attribute_value(&event, "size")
                        .parse()
                        .expect("File size must be an unsigned integer"),
                );
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// Helper function to verify file presence in XML
fn assert_file_in_xml(xml_content: &str, filename: &str, should_exist: bool) {
    let pattern = format!(r#"<File name="{}""#, filename);
    let contains = predicate::str::contains(&pattern).eval(xml_content);
    if should_exist {
        assert!(contains, "XML does not contain {}", filename);
    } else {
        assert!(!contains, "XML contains {}", filename);
    }
}

/// Helper function to verify folder presence in XML
fn assert_folder_in_xml(xml_content: &str, foldername: &str, should_exist: bool) {
    let pattern = format!(r#"<Folder name="{}""#, foldername);
    let contains = predicate::str::contains(&pattern).eval(xml_content);
    if should_exist {
        assert!(contains, "XML does not contain folder {}", foldername);
    } else {
        assert!(!contains, "XML contains folder {}", foldername);
    }
}

/// Helper function to decompress gzip file and return content
fn decompress_gzip_file(file_path: &Path) -> String {
    let compressed_file = File::open(file_path).expect("Failed to open compressed file");
    let mut decoder = GzDecoder::new(compressed_file);
    let mut decompressed_content = String::new();
    decoder
        .read_to_string(&mut decompressed_content)
        .expect("Failed to decompress gzip file");
    decompressed_content
}

#[test]
fn test_non_tty_overwrite_requires_force() {
    let temp_dir =
        create_simple_test_directory("gpscan_non_tty_overwrite", "content A", "content B");
    let dir_path = temp_dir.path();

    // 1) Create initial output file so the target exists
    let expected_output = dir_path.join("data.gpscan");
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap()).arg("-o").arg("data");
    cmd.current_dir(dir_path);
    cmd.assert().success();
    assert!(expected_output.exists());

    // 2) In non-TTY (test runner is non-TTY), without --force -> expect failure
    let mut cmd2 = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd2.arg(dir_path.to_str().unwrap()).arg("-o").arg("data");
    cmd2.current_dir(dir_path);
    cmd2.assert().failure().stderr(predicate::str::contains(
        "Refusing to overwrite existing file without --force",
    ));
}

#[test]
fn test_non_tty_overwrite_with_force_succeeds() {
    let temp_dir = create_simple_test_directory("gpscan_force_overwrite", "content C", "content D");
    let dir_path = temp_dir.path();

    // 1) Create the initial target file
    let target_output = dir_path.join("target.gpscan");
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap()).arg("-o").arg("target");
    cmd.current_dir(dir_path);
    cmd.assert().success();
    assert!(target_output.exists());

    // 2) In non-TTY, with --force -> expect success
    let mut cmd2 = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd2.arg(dir_path.to_str().unwrap())
        .arg("-o")
        .arg("target")
        .arg("--force");
    cmd2.current_dir(dir_path);
    cmd2.assert().success();
}

#[test]
fn test_gpscan_output() {
    // Set up a temporary directory structure for testing:
    //
    // gpscan_test
    // ├── file1.txt
    // ├── empty_file.txt
    // ├── subdir
    // │   ├── file2.txt
    // │   └── hardlink_to_file2 -> file2.txt
    // ├── empty_dir
    // ├── symlink_to_file1 -> file1.txt
    // └── symlink_to_subdir -> subdir
    //
    let temp_dir = create_test_directory("gpscan_test");
    let dir_path = temp_dir.path();

    // Run `gpscan` and capture its output
    let xml_output = run_gpscan(dir_path, &[]);

    // Check if the XML output contains expected entries for non-empty files and folders
    assert_file_in_xml(&xml_output, "file1.txt", true);
    assert_folder_in_xml(&xml_output, "subdir", true);
    assert_file_in_xml(&xml_output, "file2.txt", true);

    // Check if the XML output does NOT contain empty files, empty folders, or symbolic links
    assert_file_in_xml(&xml_output, "empty_file.txt", false);
    assert_folder_in_xml(&xml_output, "empty_dir", false);
    assert_file_in_xml(&xml_output, "symlink_to_file1", false);
    assert_folder_in_xml(&xml_output, "symlink_to_subdir", false);
    assert_file_in_xml(&xml_output, "hardlink_to_file2", false);

    // Test XML structure
    assert_xml_structure(&xml_output);
    assert!(
        xml_output.contains("fileSizeMeasure=\"physical\""),
        "Expected physical measure by default"
    );

    // Test --zero-files option
    let xml_output_zero = run_gpscan(dir_path, &["--zero-files"]);
    assert_file_in_xml(&xml_output_zero, "empty_file.txt", true);
    assert!(xml_output_zero.contains("fileSizeMeasure=\"physical\""));

    // Test --empty-folders option
    let xml_output_empty = run_gpscan(dir_path, &["--empty-folders"]);
    assert_folder_in_xml(&xml_output_empty, "empty_dir", true);
    assert!(xml_output_empty.contains("fileSizeMeasure=\"physical\""));

    // Test apparent size (logical)
    let xml_output_logical = run_gpscan(dir_path, &["--apparent-size"]);
    assert!(
        xml_output_logical.contains("fileSizeMeasure=\"logical\""),
        "Expected logical measure when --apparent-size is set"
    );
    assert_file_in_xml(&xml_output_logical, "hardlink_to_file2", true);
}

#[test]
fn test_physical_and_apparent_sizes_and_hard_link_accounting() {
    let temp_dir = TempDir::with_prefix("gpscan_size_modes").expect("Failed to create temp dir");
    let original = temp_dir.path().join("a-original.bin");
    let hard_link = temp_dir.path().join("b-hard-link.bin");
    fs::write(&original, b"small").expect("Failed to write test file");
    fs::hard_link(&original, &hard_link).expect("Failed to create hard link");
    fs::write(&hard_link, vec![0x5a; 12_345]).expect("Failed to grow file through its other link");

    // An NTFS directory listing can still have the old size for the original name.
    // Run the scanner before querying the file directly to leave that case intact.
    let apparent_xml = run_gpscan(temp_dir.path(), &["--apparent-size"]);
    let physical_xml = run_gpscan(temp_dir.path(), &[]);
    let metadata = fs::metadata(&original).expect("Failed to read test metadata");

    assert_xml_structure(&physical_xml);
    assert_xml_structure(&apparent_xml);
    assert_eq!(
        file_size_in_xml(&physical_xml, "a-original.bin"),
        Some(metadata.file_size(false))
    );
    assert_eq!(file_size_in_xml(&physical_xml, "b-hard-link.bin"), None);
    assert_eq!(
        file_size_in_xml(&apparent_xml, "a-original.bin"),
        Some(12_345)
    );
    assert_eq!(
        file_size_in_xml(&apparent_xml, "b-hard-link.bin"),
        Some(12_345)
    );
}

#[test]
fn test_gpscan_skips_effectively_empty_folders() {
    let temp_dir =
        create_simple_test_directory("gpscan_effectively_empty", "root content", "nested content");
    let dir_path = temp_dir.path();
    let empty_after_filtering = dir_path.join("empty_after_filtering");
    fs::create_dir(&empty_after_filtering).expect("Failed to create test dir");
    File::create(empty_after_filtering.join("zero-byte.txt")).expect("Failed to create empty file");

    let xml_output = run_gpscan(dir_path, &[]);
    assert_folder_in_xml(&xml_output, "empty_after_filtering", false);
    assert_file_in_xml(&xml_output, "zero-byte.txt", false);

    let xml_output_empty = run_gpscan(dir_path, &["--empty-folders"]);
    assert_folder_in_xml(&xml_output_empty, "empty_after_filtering", true);
    assert_file_in_xml(&xml_output_empty, "zero-byte.txt", false);

    let xml_output_zero = run_gpscan(dir_path, &["--zero-files"]);
    assert_folder_in_xml(&xml_output_zero, "empty_after_filtering", true);
    assert_file_in_xml(&xml_output_zero, "zero-byte.txt", true);
}

#[test]
fn test_gpscan_preserves_empty_root_folder() {
    let temp_dir = TempDir::with_prefix("gpscan_empty_root").expect("Failed to create temp dir");
    let xml_output = run_gpscan(temp_dir.path(), &[]);

    assert_xml_structure(&xml_output);
    assert_eq!(
        xml_output.matches("<Folder ").count(),
        1,
        "Expected empty root directory to be represented by a Folder element"
    );
}

#[test]
fn test_gpscan_preserves_root_folder_with_only_zero_byte_files() {
    let temp_dir =
        TempDir::with_prefix("gpscan_zero_only_root").expect("Failed to create temp dir");
    File::create(temp_dir.path().join("zero-byte.txt")).expect("Failed to create empty file");

    let xml_output = run_gpscan(temp_dir.path(), &[]);

    assert_xml_structure(&xml_output);
    assert_eq!(
        xml_output.matches("<Folder ").count(),
        1,
        "Expected root directory to be represented even when all files are filtered"
    );
    assert_file_in_xml(&xml_output, "zero-byte.txt", false);
}

#[cfg(not(target_os = "windows"))]
#[test]
fn test_gpscan_escapes_file_names_once() {
    let temp_dir = TempDir::with_prefix("gpscan_xml_escaping").expect("Failed to create temp dir");
    let dir_path = temp_dir.path();

    let filenames = [
        "a&b.txt",
        "a<b.txt",
        "a>b.txt",
        "a\"b.txt",
        "a'b.txt",
        "file\x0c.txt",
    ];

    for filename in filenames {
        let mut file = File::create(dir_path.join(filename)).expect("Failed to create test file");
        writeln!(file, "content").expect("Failed to write test file");
    }

    let xml_output = run_gpscan(dir_path, &[]);

    assert!(xml_output.contains(r#"<File name="a&amp;b.txt""#));
    assert!(xml_output.contains(r#"<File name="a&lt;b.txt""#));
    assert!(xml_output.contains(r#"<File name="a&gt;b.txt""#));
    assert!(xml_output.contains(r#"<File name="a&quot;b.txt""#));
    assert!(xml_output.contains(r#"<File name="a&apos;b.txt""#));
    assert!(xml_output.contains(r#"<File name="file?.txt""#));
    assert!(!xml_output.contains("&amp;amp;"));
    assert!(!xml_output.contains("&amp;lt;"));
    assert!(!xml_output.contains("&amp;gt;"));
    assert!(!xml_output.contains("&amp;quot;"));
    assert!(!xml_output.contains("&amp;apos;"));
    assert_xml_structure(&xml_output);
}

#[test]
fn test_gpscan_with_output_file() {
    let temp_dir = create_simple_test_directory("gpscan_test_output", "Content for file1", "");
    let dir_path = temp_dir.path();

    // Specify an output file - should automatically get .gpscan extension and be gzip compressed
    let expected_output_file_path = dir_path.join("output.xml.gpscan");

    // Run `gpscan` with an output file specified
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap())
        .arg("-o")
        .arg("output.xml");
    cmd.current_dir(dir_path);
    cmd.assert().success();

    // The file should be gzip compressed with .gpscan extension
    assert!(
        expected_output_file_path.exists(),
        "Expected output file with .gpscan extension was not created"
    );

    // Decompress and verify the output
    let decompressed_content = decompress_gzip_file(&expected_output_file_path);
    assert_file_in_xml(&decompressed_content, "file1.txt", true);
    assert_file_in_xml(&decompressed_content, "output.xml.gpscan", false);
    assert_xml_structure(&decompressed_content);
}

#[test]
fn test_gpscan_skips_output_file_inside_scanned_directory() {
    let temp_dir = create_simple_test_directory("gpscan_skip_own_output", "Content for file1", "");
    let dir_path = temp_dir.path();
    let expected_output_file_path = dir_path.join("result.gpscan");
    fs::write(&expected_output_file_path, "previous scan").unwrap();
    fs::write(dir_path.join("result-backup.gpscan"), "unrelated file").unwrap();

    let nested_dir = dir_path.join("subdir").join("nested");
    fs::create_dir(&nested_dir).unwrap();
    for i in 0..160 {
        fs::write(nested_dir.join(format!("entry-{i:03}.txt")), "sample").unwrap();
    }

    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.args([".", "-o", "result", "--no-gzip", "--force"]);
    cmd.current_dir(dir_path);
    cmd.assert().success();

    let content =
        fs::read_to_string(&expected_output_file_path).expect("Failed to read output file");
    assert!(
        content.len() > 8 * 1024,
        "Scan should exceed one output buffer"
    );
    assert_file_in_xml(&content, "file1.txt", true);
    assert_file_in_xml(&content, "result-backup.gpscan", true);
    assert_folder_in_xml(&content, "nested", true);
    assert_eq!(content.matches("<File name=\"entry-").count(), 160);
    assert_file_in_xml(&content, "result.gpscan", false);
    assert!(
        !content.contains(".gpscan.tmp."),
        "XML should not include the temporary output file"
    );
    assert_xml_structure(&content);
}

#[cfg(not(target_os = "windows"))]
#[test]
fn test_gpscan_refuses_symlink_output_without_truncating_target() {
    let temp_dir = create_simple_test_directory("gpscan_symlink_output", "test content", "");
    let dir_path = temp_dir.path();
    let target_path = dir_path.join("target.txt");
    let symlink_path = dir_path.join("linked-output.gpscan");

    fs::write(&target_path, "keep this content").expect("Failed to write symlink target");
    create_file_symlink(&target_path, &symlink_path).expect("Failed to create output symlink");

    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap())
        .arg("-o")
        .arg(symlink_path.to_str().unwrap())
        .arg("--force");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("symbolic link"));
    assert_eq!(
        fs::read_to_string(&target_path).expect("Failed to read symlink target"),
        "keep this content"
    );
    assert!(
        fs::symlink_metadata(&symlink_path)
            .expect("Failed to stat output symlink")
            .file_type()
            .is_symlink(),
        "Output symlink should not be replaced"
    );
}

#[test]
fn test_gpscan_invalid_output_path() {
    let temp_dir = create_simple_test_directory("gpscan_invalid_output", "test content", "");
    let dir_path = temp_dir.path();

    // Specify an invalid output file path
    let invalid_output_path = dir_path.join("nonexistent_directory/output.xml");

    // Run `gpscan` with an invalid output file path
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap())
        .arg("-o")
        .arg(invalid_output_path.to_str().unwrap());

    cmd.assert()
        .code(1)
        .stdout(predicate::str::is_empty())
        .stderr(predicate::str::contains("[gpscan] [ERROR]"));
    assert!(!invalid_output_path.parent().unwrap().exists());
}

#[cfg(windows)]
#[test]
fn test_gpscan_identifies_hard_links_without_reading_locked_file_contents() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_WRITE;

    let dir = TempDir::with_prefix("gpscan_locked_file").unwrap();
    let original = dir.path().join("a-locked.bin");
    fs::write(&original, "file in use").unwrap();
    fs::hard_link(&original, dir.path().join("b-linked.bin")).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_WRITE)
        .open(&original)
        .unwrap();

    let xml = run_gpscan(dir.path(), &[]);
    assert_xml_structure(&xml);
    assert_file_in_xml(&xml, "a-locked.bin", true);
    assert_file_in_xml(&xml, "b-linked.bin", false);
    drop(lock);
}

#[cfg(windows)]
#[test]
fn test_gpscan_writes_long_absolute_and_relative_output_paths() {
    let dir = create_simple_test_directory("gpscan_long_output", "test content", "");
    let relative_parent = ["a".repeat(90), "b".repeat(90), "c".repeat(90)]
        .iter()
        .collect::<std::path::PathBuf>();
    let absolute_parent = dir.path().join(&relative_parent);
    fs::create_dir_all(&absolute_parent).unwrap();

    for output in [
        relative_parent.join("relative.gpscan"),
        absolute_parent.join("absolute.gpscan"),
        dir.path().join(format!("{}.gpscan", "a".repeat(243))),
    ] {
        let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
        cmd.current_dir(dir.path())
            .arg(".")
            .arg("--no-gzip")
            .arg("-o")
            .arg(&output);
        cmd.assert().success();
        assert_xml_structure(&fs::read_to_string(dir.path().join(output)).unwrap());
    }
}

#[cfg(windows)]
#[test]
fn test_gpscan_preserves_uppercase_output_extension() {
    let dir = create_simple_test_directory("gpscan_uppercase_output", "test content", "");
    let output = dir.path().join("report.GPSCAN");
    fs::write(&output, "original report").unwrap();

    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.current_dir(dir.path())
        .args([".", "-o", "report.GPSCAN"]);
    cmd.assert().failure().stderr(predicate::str::contains(
        "Refusing to overwrite existing file without --force",
    ));
    assert_eq!(fs::read_to_string(output).unwrap(), "original report");
    assert!(!dir.path().join("report.GPSCAN.gpscan").exists());
}

#[test]
fn test_gpscan_rejects_output_with_terminal_dot_component() {
    let dir = create_simple_test_directory("gpscan_dot_output", "test content", "");
    fs::create_dir(dir.path().join("out")).unwrap();
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.current_dir(dir.path()).args([".", "-o", "out/."]);
    cmd.assert().failure().stderr(predicate::str::contains(
        "Output path looks like a directory",
    ));
    assert!(!dir.path().join("out.gpscan").exists());
}

#[test]
fn test_gzip_and_no_gzip_conflict() {
    let temp_dir = create_simple_test_directory("gpscan_gzip_conflict", "test content", "");
    let dir_path = temp_dir.path();

    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap())
        .arg("--gzip")
        .arg("--no-gzip");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("cannot be used with"));
}

#[test]
fn test_compression_level_and_no_gzip_conflict() {
    let temp_dir = create_simple_test_directory("gpscan_level_conflict", "test content", "");
    let dir_path = temp_dir.path();

    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap())
        .arg("-o")
        .arg("result")
        .arg("--no-gzip")
        .arg("--compression-level")
        .arg("9");

    cmd.assert()
        .failure()
        .stderr(predicate::str::contains("cannot be used with"));
}

#[test]
fn test_stdout_compression_level_implies_gzip() {
    let temp_dir = create_simple_test_directory("gpscan_stdout_level", "test content", "");
    let dir_path = temp_dir.path();

    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap())
        .arg("--compression-level")
        .arg("9");
    let stdout_bytes = cmd.assert().success().get_output().stdout.clone();

    assert!(!stdout_bytes.is_empty(), "No output received");
    assert_eq!(stdout_bytes[0], 0x1f, "First byte should be 0x1f for gzip");
    assert_eq!(stdout_bytes[1], 0x8b, "Second byte should be 0x8b for gzip");
}

#[test]
fn test_gpscan_with_gzip_compression() {
    let temp_dir = create_simple_test_directory(
        "gpscan_gzip_test",
        "Content for gzip compression test",
        "Another file for gzip test",
    );
    let dir_path = temp_dir.path();

    // Test file output - should be gzip compressed by default with .gpscan extension
    // Input: "output.xml.gz" -> Output: "output.xml.gz.gpscan" (gzip compressed)
    let expected_output_file_path = dir_path.join("output.xml.gz.gpscan");
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap())
        .arg("-o")
        .arg("output.xml.gz");
    cmd.current_dir(dir_path);
    cmd.assert().success();

    // Verify the compressed file exists and decompress it
    assert!(
        expected_output_file_path.exists(),
        "Gzip compressed output file was not created"
    );
    let decompressed_content = decompress_gzip_file(&expected_output_file_path);

    // Verify the decompressed XML content
    assert_file_in_xml(&decompressed_content, "file1.txt", true);
    assert_folder_in_xml(&decompressed_content, "subdir", true);
    assert_file_in_xml(&decompressed_content, "file2.txt", true);
    assert_xml_structure(&decompressed_content);

    // Test --no-gzip flag - should create uncompressed .gpscan file
    let temp_dir2 = create_simple_test_directory(
        "gpscan_no_gzip_test",
        "Content for no gzip test",
        "Another file for no gzip test",
    );
    let dir_path2 = temp_dir2.path();

    let expected_output_file_path2 = dir_path2.join("output2.gpscan");
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path2.to_str().unwrap())
        .arg("-o")
        .arg("output2")
        .arg("--no-gzip");
    cmd.current_dir(dir_path2);
    cmd.assert().success();

    // Verify the uncompressed file exists and read it directly
    assert!(
        expected_output_file_path2.exists(),
        "Uncompressed output file was not created"
    );
    let content =
        fs::read_to_string(&expected_output_file_path2).expect("Failed to read uncompressed file");

    // Verify the XML content
    assert_file_in_xml(&content, "file1.txt", true);
    assert_folder_in_xml(&content, "subdir", true);
    assert_file_in_xml(&content, "file2.txt", true);
    assert_xml_structure(&content);
}

#[test]
fn test_gpscan_with_auto_gzip_detection() {
    let temp_dir = create_simple_test_directory(
        "gpscan_auto_gzip_test",
        "Content for auto gzip detection test",
        "",
    );
    let dir_path = temp_dir.path();

    // Test file output with .gpscan extension - should be gzip compressed by default
    let expected_output_file_path = dir_path.join("auto_output.gpscan");
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap())
        .arg("-o")
        .arg("auto_output.gpscan");
    cmd.current_dir(dir_path);
    cmd.assert().success();

    // Verify the compressed file exists and decompress it
    assert!(
        expected_output_file_path.exists(),
        "Auto-detected gzip compressed output file was not created"
    );
    let decompressed_content = decompress_gzip_file(&expected_output_file_path);

    // Verify the decompressed XML content
    assert_file_in_xml(&decompressed_content, "file1.txt", true);
    assert_xml_structure(&decompressed_content);
}

#[test]
fn test_gpscan_stdout_compression() {
    let temp_dir =
        create_simple_test_directory("gpscan_stdout_test", "Content for stdout test", "");
    let dir_path = temp_dir.path();

    // Test stdout without --gzip flag - should output plain text
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap());
    let stdout_content = {
        let stdout = cmd.assert().success().get_output().stdout.clone();
        String::from_utf8_lossy(&stdout).to_string()
    };

    // Should be plain XML
    assert_xml_structure(&stdout_content);
    assert_file_in_xml(&stdout_content, "file1.txt", true);

    // Test stdout with --gzip flag - should output compressed data
    let mut cmd = assert_cmd::cargo::cargo_bin_cmd!("gpscan");
    cmd.arg(dir_path.to_str().unwrap()).arg("--gzip");
    let stdout_bytes = cmd.assert().success().get_output().stdout.clone();

    // The output should be gzip compressed (binary data)
    // We can verify this by checking that it's not valid UTF-8 plain text XML
    assert!(!stdout_bytes.is_empty(), "No output received");

    // Gzip files start with magic bytes 0x1f, 0x8b
    assert_eq!(stdout_bytes[0], 0x1f, "First byte should be 0x1f for gzip");
    assert_eq!(stdout_bytes[1], 0x8b, "Second byte should be 0x8b for gzip");
}
