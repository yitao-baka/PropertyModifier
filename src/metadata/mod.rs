use std::fs::File;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};

mod atomic;
mod audio_tags;
mod filesystem;
mod image_exif;
mod matroska;
mod model;
mod odf;
mod ole;
mod ooxml;
mod pdf;
mod util;
mod xml;
mod ziputil;

pub use atomic::SaveResult;
pub use model::{
    CustomProperty, CustomValueKind, FIELD_COUNT, FieldSet, FieldSlot, FileAttributes, FormatKind,
    LoadedDocument,
};

use model::FormatReadResult;

fn read_magic(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0u8; 1024];
    let count = file.read(&mut buffer)?;
    buffer.truncate(count);
    Ok(buffer)
}

fn magic_is_cfb(magic: &[u8]) -> bool {
    magic.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
}

fn magic_is_zip(magic: &[u8]) -> bool {
    magic.starts_with(b"PK")
}

fn magic_is_pdf(magic: &[u8]) -> bool {
    magic.windows(5).any(|window| window == b"%PDF-")
}

fn infer_zip_format(path: &Path) -> Option<FormatKind> {
    if let Ok(mimetype) = ziputil::read_entry(path, "mimetype") {
        if let Some(bytes) = mimetype {
            let value = String::from_utf8_lossy(&bytes);
            if value.contains("opendocument.text") {
                return Some(FormatKind::Odt);
            }
            if value.contains("opendocument.spreadsheet") {
                return Some(FormatKind::Ods);
            }
            if value.contains("opendocument.presentation") {
                return Some(FormatKind::Odp);
            }
        }
    }
    let entries = ziputil::entry_names(path).ok()?;
    if entries.iter().any(|name| name == "[Content_Types].xml") {
        if entries.iter().any(|name| name == "word/document.xml") {
            return Some(FormatKind::Docx);
        }
        if entries.iter().any(|name| name == "xl/workbook.xml") {
            return Some(FormatKind::Xlsx);
        }
        if entries.iter().any(|name| name == "ppt/presentation.xml") {
            return Some(FormatKind::Pptx);
        }
    }
    None
}

fn detect_format(path: &Path, initial: FormatKind, magic: &[u8]) -> FormatKind {
    if magic_is_pdf(magic) {
        return FormatKind::Pdf;
    }
    if magic.is_empty() {
        return initial;
    }
    if magic_is_zip(magic) {
        if let Some(inferred) = infer_zip_format(path) {
            return inferred;
        }
        return initial;
    }
    if magic.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return FormatKind::Jpeg;
    }
    if magic.starts_with(b"\x89PNG\r\n\x1A\n") {
        return FormatKind::Png;
    }
    if magic.starts_with(b"II*\0") || magic.starts_with(b"MM\0*") {
        return FormatKind::Tiff;
    }
    if matroska::has_magic(magic) {
        return FormatKind::Matroska;
    }
    if magic.len() >= 12 && magic.starts_with(b"RIFF") && &magic[8..12] == b"WEBP" {
        return FormatKind::Webp;
    }
    initial
}

fn fallback_result(message: String) -> FormatReadResult {
    FormatReadResult {
        write_notice: None,
        fields: FieldSet::default(),
        custom: Vec::new(),
        custom_enabled: false,
        editable: false,
        read_only_reason: None,
        warning: Some(message),
    }
}

fn unsupported_result(format: FormatKind) -> FormatReadResult {
    let message = if format == FormatKind::Unknown {
        "该格式暂未提供内嵌元数据编辑，可查看并修改文件系统属性。".to_string()
    } else {
        "没有找到该文件可编辑的元数据。".to_string()
    };
    fallback_result(message)
}

pub fn load_document(path: &Path) -> Result<LoadedDocument> {
    let mut file = model::FileProperties::from_path(path)?;
    let magic = read_magic(path).unwrap_or_default();
    let mut format = detect_format(path, file.format, &magic);
    if magic_is_zip(&magic) && matches!(format, FormatKind::Doc | FormatKind::Xls | FormatKind::Ppt)
    {
        format = infer_zip_format(path).unwrap_or(format);
    }
    file.format = format;

    let result = match format {
        FormatKind::Docx | FormatKind::Xlsx | FormatKind::Pptx => {
            if magic_is_zip(&magic) {
                ooxml::read(path, format)
            } else if magic_is_cfb(&magic) {
                let legacy = ole::read(path, format);
                if let Ok(read_result) = &legacy {
                    if read_result.editable {
                        let actual = match format {
                            FormatKind::Docx => FormatKind::Doc,
                            FormatKind::Xlsx => FormatKind::Xls,
                            FormatKind::Pptx => FormatKind::Ppt,
                            _ => format,
                        };
                        file.format = actual;
                    }
                }
                legacy
            } else {
                Ok(fallback_result(
                    "文件扩展名表示 Office 文档，但内容不是有效的 ZIP 或 OLE 容器。".into(),
                ))
            }
        }
        FormatKind::Odt | FormatKind::Ods | FormatKind::Odp => {
            if magic_is_zip(&magic) {
                odf::read(path, format)
            } else {
                Ok(fallback_result(
                    "文件扩展名表示 ODF，但内容不是有效的 ZIP 包。".into(),
                ))
            }
        }
        FormatKind::Doc | FormatKind::Xls | FormatKind::Ppt => {
            if magic_is_cfb(&magic) {
                ole::read(path, format)
            } else {
                Ok(fallback_result(
                    "文件不是有效的旧版 Office 复合文档。".into(),
                ))
            }
        }
        FormatKind::Pdf => pdf::read(path, format),
        FormatKind::Jpeg | FormatKind::Png | FormatKind::Tiff | FormatKind::Webp => {
            image_exif::read(path, format)
        }
        FormatKind::Matroska => matroska::read(path, format),
        FormatKind::Audio => audio_tags::read(path, format),
        FormatKind::Unknown => Ok(unsupported_result(format)),
    }
    .unwrap_or_else(|error| fallback_result(format!("读取元数据失败：{error}")));
    if file.format != format {
        format = file.format;
    }

    Ok(LoadedDocument {
        format,
        file,
        fields: result.fields,
        custom: result.custom,
        custom_enabled: result.custom_enabled,
        metadata_editable: result.editable,
        read_only_reason: result.read_only_reason,
        warning: result.warning,
        write_notice: result.write_notice,
    })
}

pub fn save_document(
    document: &LoadedDocument,
    fields: &FieldSet,
    custom: &[CustomProperty],
    attributes: FileAttributes,
    target: &Path,
    write_metadata: bool,
) -> Result<SaveResult> {
    if !write_metadata {
        if target == document.file.path.as_path() {
            filesystem::apply_attributes(target, attributes)?;
            return Ok(SaveResult { backup_path: None });
        }
        return atomic::transform_and_replace(&document.file.path, target, attributes, |_, _| {
            Ok(atomic::SaveOutput::ModifiedCopy)
        });
    }
    if !document.metadata_editable {
        return Err(anyhow::anyhow!("当前文件的内嵌元数据为只读状态"));
    }

    let format = document.format;
    let update_custom = document.custom_enabled;
    atomic::transform_and_replace(
        &document.file.path,
        target,
        attributes,
        |work_path, output_path| match format {
            FormatKind::Docx | FormatKind::Xlsx | FormatKind::Pptx => {
                ooxml::save(work_path, output_path, fields, custom, update_custom)
                    .map(|_| atomic::SaveOutput::SeparateOutput)
            }
            FormatKind::Odt | FormatKind::Ods | FormatKind::Odp => {
                odf::save(work_path, output_path, fields, custom, update_custom)
                    .map(|_| atomic::SaveOutput::SeparateOutput)
            }
            FormatKind::Doc | FormatKind::Xls | FormatKind::Ppt => {
                ole::save(work_path, output_path, fields)
            }
            FormatKind::Pdf => pdf::save(work_path, output_path, fields),
            FormatKind::Jpeg | FormatKind::Png | FormatKind::Tiff | FormatKind::Webp => {
                image_exif::save(work_path, output_path, fields)
            }
            FormatKind::Matroska => matroska::save(work_path, output_path, fields),
            FormatKind::Audio => audio_tags::save(work_path, output_path, fields),
            FormatKind::Unknown => Err(anyhow::anyhow!("当前格式不支持元数据写入")),
        },
    )
    .context("保存文件失败")
}

#[cfg(test)]
mod tests;
