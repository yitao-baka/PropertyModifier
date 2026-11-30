use std::fs;
use std::path::{Path, PathBuf};

use tempfile::tempdir;

use super::*;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join(name)
}

fn copy_fixture(name: &str, directory: &Path) -> PathBuf {
    let target = directory.join(name);
    fs::copy(fixture(name), &target).unwrap();
    target
}

fn set(fields: &mut FieldSet, slot: FieldSlot, value: &str) {
    fields.set_value(slot, value);
}

#[test]
fn loads_and_saves_ooxml_with_custom_properties() {
    let directory = tempdir().unwrap();
    let path = copy_fixture("sample.docx", directory.path());
    let mut document = load_document(&path).unwrap();
    assert_eq!(document.fields.value(FieldSlot::Title), "Fixture title");
    assert_eq!(document.fields.value(FieldSlot::Author), "Fixture author");
    assert_eq!(
        document.fields.value(FieldSlot::Extended1),
        "Fixture Company"
    );
    assert!(document.metadata_editable);

    set(&mut document.fields, FieldSlot::Title, "更新后的标题");
    set(&mut document.fields, FieldSlot::Subject, "更新后的主题");
    set(&mut document.fields, FieldSlot::Keywords, "word, metadata");
    set(&mut document.fields, FieldSlot::Extended1, "新公司");
    set(&mut document.fields, FieldSlot::Created, "2026-11-30 12:34");
    set(
        &mut document.fields,
        FieldSlot::Modified,
        "2026-11-30 13:45",
    );
    document.custom.push(CustomProperty::new(
        "项目编号",
        "PM-2026-001",
        CustomValueKind::Text,
    ));
    document.custom.push(CustomProperty::new(
        "版本号",
        "1.25",
        CustomValueKind::Number,
    ));
    document.custom.push(CustomProperty::new(
        "已完成",
        "是",
        CustomValueKind::Boolean,
    ));
    document.custom.push(CustomProperty::new(
        "截止日期",
        "2026-12-31 18:00",
        CustomValueKind::Date,
    ));

    let attributes = document.file_attributes();
    let result = save_document(
        &document,
        &document.fields,
        &document.custom,
        attributes,
        &path,
        true,
    )
    .unwrap();
    assert!(
        result
            .backup_path
            .as_ref()
            .is_some_and(|path| path.exists())
    );

    let reloaded = load_document(&path).unwrap();
    assert_eq!(reloaded.fields.value(FieldSlot::Title), "更新后的标题");
    assert_eq!(reloaded.fields.value(FieldSlot::Subject), "更新后的主题");
    assert_eq!(reloaded.fields.value(FieldSlot::Extended1), "新公司");
    assert_eq!(
        reloaded.fields.value(FieldSlot::Created),
        "2026-11-30 12:34"
    );
    assert_eq!(
        reloaded.fields.value(FieldSlot::Modified),
        "2026-11-30 13:45"
    );
    assert_eq!(reloaded.custom.len(), 4);
    let find_custom = |name: &str| {
        reloaded
            .custom
            .iter()
            .find(|property| property.name == name)
            .unwrap()
    };
    assert_eq!(find_custom("项目编号").value, "PM-2026-001");
    assert_eq!(find_custom("版本号").value, "1.25");
    assert_eq!(find_custom("已完成").value, "是");
    assert_eq!(find_custom("截止日期").value, "2026-12-31 18:00");

    let names = ziputil::entry_names(&path).unwrap();
    assert!(names.iter().any(|name| name == "docProps/custom.xml"));
    let relationships = ziputil::read_entry(&path, "_rels/.rels").unwrap().unwrap();
    let relationships = String::from_utf8(relationships).unwrap();
    assert!(relationships.contains("docProps/custom.xml"));
    let content_types = ziputil::read_entry(&path, "[Content_Types].xml")
        .unwrap()
        .unwrap();
    let content_types = String::from_utf8(content_types).unwrap();
    assert!(content_types.contains("/docProps/custom.xml"));
}

#[test]
fn loads_all_ooxml_types() {
    for name in ["sample.docx", "sample.xlsx", "sample.pptx"] {
        let path = fixture(name);
        let document = load_document(&path).unwrap();
        assert!(document.metadata_editable, "{name}");
        assert_eq!(document.fields.value(FieldSlot::Title), "Fixture title");
    }
}

#[test]
fn loads_and_saves_odf() {
    let directory = tempdir().unwrap();
    let path = copy_fixture("sample.odt", directory.path());
    let mut document = load_document(&path).unwrap();
    assert_eq!(document.fields.value(FieldSlot::Title), "ODF Fixture");
    assert_eq!(document.fields.value(FieldSlot::Keywords), "one, two");
    assert_eq!(document.custom[0].name, "Project");

    set(&mut document.fields, FieldSlot::Title, "Updated ODT");
    set(
        &mut document.fields,
        FieldSlot::Keywords,
        "alpha，beta；gamma",
    );
    set(&mut document.fields, FieldSlot::Language, "zh-CN");
    document.custom[0].value = "Updated Project".into();
    let attributes = document.file_attributes();
    save_document(
        &document,
        &document.fields,
        &document.custom,
        attributes,
        &path,
        true,
    )
    .unwrap();

    let reloaded = load_document(&path).unwrap();
    assert_eq!(reloaded.fields.value(FieldSlot::Title), "Updated ODT");
    assert_eq!(
        reloaded.fields.value(FieldSlot::Keywords),
        "alpha, beta, gamma"
    );
    assert_eq!(reloaded.fields.value(FieldSlot::Language), "zh-CN");
    assert_eq!(reloaded.custom[0].value, "Updated Project");
}

#[test]
fn loads_and_saves_pdf_info() {
    let directory = tempdir().unwrap();
    let path = copy_fixture("sample.pdf", directory.path());
    let mut document = load_document(&path).unwrap();
    assert_eq!(document.fields.value(FieldSlot::Title), "PDF Fixture");
    assert_eq!(document.fields.value(FieldSlot::Author), "PDF Author");

    set(&mut document.fields, FieldSlot::Title, "Updated PDF");
    set(&mut document.fields, FieldSlot::Author, "Updated Author");
    set(&mut document.fields, FieldSlot::Keywords, "pdf, updated");
    set(&mut document.fields, FieldSlot::Created, "2026-11-30 10:00");
    set(
        &mut document.fields,
        FieldSlot::Modified,
        "2026-11-30 11:00",
    );
    let attributes = document.file_attributes();
    save_document(
        &document,
        &document.fields,
        &document.custom,
        attributes,
        &path,
        true,
    )
    .unwrap();

    let reloaded = load_document(&path).unwrap();
    assert_eq!(reloaded.fields.value(FieldSlot::Title), "Updated PDF");
    assert_eq!(reloaded.fields.value(FieldSlot::Author), "Updated Author");
    assert_eq!(reloaded.fields.value(FieldSlot::Keywords), "pdf, updated");
    assert_eq!(
        reloaded.fields.value(FieldSlot::Created),
        "2026-11-30 10:00"
    );
    assert_eq!(
        reloaded.fields.value(FieldSlot::Modified),
        "2026-11-30 11:00"
    );
}

#[test]
fn loads_and_saves_jpeg_exif() {
    let directory = tempdir().unwrap();
    let path = copy_fixture("sample.jpg", directory.path());
    let mut document = load_document(&path).unwrap();
    assert!(document.metadata_editable, "{:?}", document.warning);
    set(&mut document.fields, FieldSlot::Title, "Image description");
    set(&mut document.fields, FieldSlot::Author, "Image author");
    set(&mut document.fields, FieldSlot::Category, "Copyright 2026");
    set(&mut document.fields, FieldSlot::Actor, "PropertyModifier");
    set(&mut document.fields, FieldSlot::Version, "1");
    set(&mut document.fields, FieldSlot::Created, "2026-11-30 08:30");
    let attributes = document.file_attributes();
    save_document(
        &document,
        &document.fields,
        &document.custom,
        attributes,
        &path,
        true,
    )
    .unwrap();

    let reloaded = load_document(&path).unwrap();
    assert_eq!(reloaded.fields.value(FieldSlot::Title), "Image description");
    assert_eq!(reloaded.fields.value(FieldSlot::Author), "Image author");
    assert_eq!(reloaded.fields.value(FieldSlot::Category), "Copyright 2026");
    assert_eq!(reloaded.fields.value(FieldSlot::Actor), "PropertyModifier");
    assert_eq!(reloaded.fields.value(FieldSlot::Version), "1");
}

#[test]
fn loads_and_saves_audio_tags() {
    let directory = tempdir().unwrap();
    let path = copy_fixture("sample.mp3", directory.path());
    let mut document = load_document(&path).unwrap();
    assert_eq!(document.fields.value(FieldSlot::Title), "Audio Fixture");
    assert_eq!(document.fields.value(FieldSlot::Author), "Audio Artist");

    set(&mut document.fields, FieldSlot::Title, "Updated Audio");
    set(&mut document.fields, FieldSlot::Subject, "Updated Album");
    set(&mut document.fields, FieldSlot::Category, "Electronic");
    set(&mut document.fields, FieldSlot::Version, "3");
    set(&mut document.fields, FieldSlot::Created, "2026");
    let attributes = document.file_attributes();
    save_document(
        &document,
        &document.fields,
        &document.custom,
        attributes,
        &path,
        true,
    )
    .unwrap();

    let reloaded = load_document(&path).unwrap();
    assert_eq!(reloaded.fields.value(FieldSlot::Title), "Updated Audio");
    assert_eq!(reloaded.fields.value(FieldSlot::Subject), "Updated Album");
    assert_eq!(reloaded.fields.value(FieldSlot::Category), "Electronic");
    assert_eq!(reloaded.fields.value(FieldSlot::Version), "3");
    assert_eq!(reloaded.fields.value(FieldSlot::Created), "2026");
}

#[test]
fn unknown_files_still_support_attribute_updates() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("notes.unknown");
    fs::write(&path, b"plain text").unwrap();
    let document = load_document(&path).unwrap();
    assert!(!document.metadata_editable);
    assert!(document.read_only_reason.is_none());
    let attributes = FileAttributes {
        readonly: false,
        hidden: false,
        archive: true,
    };
    save_document(
        &document,
        &document.fields,
        &document.custom,
        attributes,
        &path,
        false,
    )
    .unwrap();
}
