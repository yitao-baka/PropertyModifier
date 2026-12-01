use std::path::Path;

use anyhow::{Context, Result, anyhow};
use little_exif::exif_tag::ExifTag;
use little_exif::metadata::Metadata;

use super::atomic::SaveOutput;
use super::model::{FieldSet, FieldSlot, FormatKind, FormatReadResult, WriteNotice};
use super::util::trim_exif_string;

fn is_missing_exif_error(error: &std::io::Error) -> bool {
    let message = error.to_string();
    [
        "No EXIF data found",
        "No metadata found",
        "No EXIF chunk according to VP8X flags",
        "Expected first chunk of WebP file to be of type 'VP8X'",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

fn tag_text(metadata: &Metadata, prototype: ExifTag) -> String {
    let endian = metadata.get_endian();
    metadata
        .get_tag(&prototype)
        .next()
        .map(|tag| trim_exif_string(&tag.value_as_u8_vec(&endian)))
        .unwrap_or_default()
}

fn tag_u16(metadata: &Metadata, prototype: ExifTag) -> Option<u16> {
    let endian = metadata.get_endian();
    let bytes = metadata
        .get_tag(&prototype)
        .next()?
        .value_as_u8_vec(&endian);
    if bytes.len() < 2 {
        return None;
    }
    Some(match endian {
        little_exif::endian::Endian::Little => u16::from_le_bytes([bytes[0], bytes[1]]),
        little_exif::endian::Endian::Big => u16::from_be_bytes([bytes[0], bytes[1]]),
    })
}

fn exif_date_to_display(value: &str) -> String {
    let trimmed = value.trim();
    if let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y:%m:%d %H:%M:%S") {
        return parsed.format("%Y-%m-%d %H:%M").to_string();
    }
    if let Ok(parsed) = chrono::NaiveDateTime::parse_from_str(trimmed, "%Y:%m:%d %H:%M") {
        return parsed.format("%Y-%m-%d %H:%M").to_string();
    }
    trimmed.to_string()
}

fn display_to_exif_date(value: &str, label: &str) -> Result<Option<String>> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    let parsed = super::util::parse_datetime_display(value)
        .ok_or_else(|| anyhow!("{label}格式无效，请使用 YYYY-MM-DD HH:MM"))?;
    Ok(Some(parsed.format("%Y:%m:%d %H:%M:%S").to_string()))
}

pub fn read(path: &Path, _format: FormatKind) -> Result<FormatReadResult> {
    let (metadata, write_notice) = match Metadata::new_from_path(path) {
        Ok(metadata) => (metadata, None),
        Err(error) if is_missing_exif_error(&error) => (
            Metadata::new(),
            Some(WriteNotice {
                message: "此图片原本没有 EXIF 元数据。保存时会新增 EXIF 结构；WebP 等格式可能同时切换为扩展容器。像素数据不会重新编码，但兼容性可能发生变化。保存前会再次确认。".into(),
                confirmation_required: true,
            }),
        ),
        Err(error) => {
            let mut fields = FieldSet::default();
            fields.disable(FieldSlot::Category, "类别");
            return Ok(FormatReadResult {
                write_notice: None,
                fields,
                custom: Vec::new(),
                custom_enabled: false,
                editable: false,
                read_only_reason: Some("图片的 EXIF 结构无法解析，当前仅显示文件系统属性。".into()),
                warning: Some(format!("EXIF 读取失败：{error}")),
            });
        }
    };

    let mut fields = FieldSet::document_standard();
    fields.set_label(FieldSlot::Title, "图像描述");
    fields.set_value(
        FieldSlot::Title,
        tag_text(&metadata, ExifTag::ImageDescription(String::new())),
    );
    fields.set_value(
        FieldSlot::Author,
        tag_text(&metadata, ExifTag::Artist(String::new())),
    );
    let copyright = tag_text(&metadata, ExifTag::Copyright(String::new()));
    if copyright.is_empty() {
        fields.disable(FieldSlot::Category, "版权");
    } else {
        fields.enable(FieldSlot::Category, "版权", copyright);
    }
    fields.disable(FieldSlot::Subject, "主题");
    fields.disable(FieldSlot::Keywords, "关键词");
    fields.disable(FieldSlot::Comments, "备注");

    fields.set_label(FieldSlot::Actor, "软件");
    fields.set_value(
        FieldSlot::Actor,
        tag_text(&metadata, ExifTag::Software(String::new())),
    );
    fields.set_label(FieldSlot::Version, "方向");
    fields.set_value(
        FieldSlot::Version,
        tag_u16(&metadata, ExifTag::Orientation(vec![]))
            .map(|value| value.to_string())
            .unwrap_or_default(),
    );
    fields.set_label(FieldSlot::Created, "拍摄时间");
    fields.set_value(
        FieldSlot::Created,
        exif_date_to_display(&tag_text(
            &metadata,
            ExifTag::DateTimeOriginal(String::new()),
        )),
    );
    fields.set_label(FieldSlot::Modified, "修改时间");
    fields.set_value(
        FieldSlot::Modified,
        exif_date_to_display(&tag_text(&metadata, ExifTag::ModifyDate(String::new()))),
    );

    fields.set_readonly(
        FieldSlot::Extended1,
        "相机品牌",
        tag_text(&metadata, ExifTag::Make(String::new())),
    );
    fields.set_readonly(
        FieldSlot::Extended2,
        "相机型号",
        tag_text(&metadata, ExifTag::Model(String::new())),
    );
    fields.set_readonly(
        FieldSlot::Status,
        "镜头",
        tag_text(&metadata, ExifTag::LensModel(String::new())),
    );
    fields.disable(FieldSlot::Language, "语言");
    let iso = tag_u16(&metadata, ExifTag::ISO(vec![]));
    if let Some(iso) = iso {
        fields.set_readonly(FieldSlot::Extended3, "ISO", iso.to_string());
    } else {
        fields.disable(FieldSlot::Extended3, "ISO");
    }
    fields.disable(FieldSlot::Link, "来源链接");

    Ok(FormatReadResult {
        write_notice,
        fields,
        custom: Vec::new(),
        custom_enabled: false,
        editable: true,
        read_only_reason: None,
        warning: None,
    })
}

fn set_or_remove_text(
    metadata: &mut Metadata,
    prototype: ExifTag,
    replacement: ExifTag,
    value: &str,
) {
    if value.trim().is_empty() {
        let _ = metadata.remove_tag(prototype);
    } else {
        metadata.set_tag(replacement);
    }
}

pub fn save(work_path: &Path, _output_path: &Path, fields: &FieldSet) -> Result<SaveOutput> {
    let mut metadata = match Metadata::new_from_path(work_path) {
        Ok(metadata) => metadata,
        Err(error) if is_missing_exif_error(&error) => Metadata::new(),
        Err(error) => return Err(error).context("无法读取待保存图片的 EXIF 信息"),
    };

    set_or_remove_text(
        &mut metadata,
        ExifTag::ImageDescription(String::new()),
        ExifTag::ImageDescription(fields.value(FieldSlot::Title).trim().to_string()),
        fields.value(FieldSlot::Title),
    );
    set_or_remove_text(
        &mut metadata,
        ExifTag::Artist(String::new()),
        ExifTag::Artist(fields.value(FieldSlot::Author).trim().to_string()),
        fields.value(FieldSlot::Author),
    );
    set_or_remove_text(
        &mut metadata,
        ExifTag::Copyright(String::new()),
        ExifTag::Copyright(fields.value(FieldSlot::Category).trim().to_string()),
        fields.value(FieldSlot::Category),
    );
    set_or_remove_text(
        &mut metadata,
        ExifTag::Software(String::new()),
        ExifTag::Software(fields.value(FieldSlot::Actor).trim().to_string()),
        fields.value(FieldSlot::Actor),
    );

    let orientation = fields.value(FieldSlot::Version).trim();
    if orientation.is_empty() {
        metadata.remove_tag(ExifTag::Orientation(vec![]));
    } else {
        let orientation: u16 = orientation
            .parse()
            .with_context(|| "方向必须是 1 到 8 之间的整数")?;
        if !(1..=8).contains(&orientation) {
            return Err(anyhow!("方向必须是 1 到 8 之间的整数"));
        }
        metadata.set_tag(ExifTag::Orientation(vec![orientation]));
    }

    let original = display_to_exif_date(fields.value(FieldSlot::Created), "拍摄时间")?;
    if let Some(value) = original {
        metadata.set_tag(ExifTag::DateTimeOriginal(value));
    } else {
        metadata.remove_tag(ExifTag::DateTimeOriginal(String::new()));
    }
    let modified = display_to_exif_date(fields.value(FieldSlot::Modified), "修改时间")?;
    if let Some(value) = modified {
        metadata.set_tag(ExifTag::ModifyDate(value));
    } else {
        metadata.remove_tag(ExifTag::ModifyDate(String::new()));
    }

    metadata
        .write_to_file(work_path)
        .context("写入 EXIF 信息失败")?;
    Ok(SaveOutput::ModifiedCopy)
}
