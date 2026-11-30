use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Local};

use super::util::{format_file_size, format_full_datetime};

pub const FIELD_COUNT: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldSlot {
    Title = 0,
    Subject = 1,
    Author = 2,
    Category = 3,
    Keywords = 4,
    Comments = 5,
    Actor = 6,
    Version = 7,
    Created = 8,
    Modified = 9,
    Extended1 = 10,
    Extended2 = 11,
    Status = 12,
    Language = 13,
    Extended3 = 14,
    Link = 15,
}

impl FieldSlot {
    pub const ALL: [Self; FIELD_COUNT] = [
        Self::Title,
        Self::Subject,
        Self::Author,
        Self::Category,
        Self::Keywords,
        Self::Comments,
        Self::Actor,
        Self::Version,
        Self::Created,
        Self::Modified,
        Self::Extended1,
        Self::Extended2,
        Self::Status,
        Self::Language,
        Self::Extended3,
        Self::Link,
    ];

    pub const fn index(self) -> usize {
        self as usize
    }

    pub const fn default_label(self) -> &'static str {
        match self {
            Self::Title => "标题",
            Self::Subject => "主题",
            Self::Author => "作者",
            Self::Category => "类别",
            Self::Keywords => "关键词",
            Self::Comments => "备注",
            Self::Actor => "上次修改者",
            Self::Version => "修订号",
            Self::Created => "创建时间",
            Self::Modified => "修改时间",
            Self::Extended1 => "公司",
            Self::Extended2 => "经理",
            Self::Status => "内容状态",
            Self::Language => "语言",
            Self::Extended3 => "版本",
            Self::Link => "超链接基址",
        }
    }
}

#[derive(Clone, Debug)]
pub struct UiField {
    pub label: String,
    pub value: String,
    pub enabled: bool,
    pub read_only: bool,
}

impl UiField {
    pub fn disabled(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: String::new(),
            enabled: false,
            read_only: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct FieldSet {
    fields: [UiField; FIELD_COUNT],
}

impl Default for FieldSet {
    fn default() -> Self {
        Self {
            fields: std::array::from_fn(|index| {
                UiField::disabled(FieldSlot::ALL[index].default_label())
            }),
        }
    }
}

impl FieldSet {
    pub fn document_standard() -> Self {
        let mut set = Self::default();
        for slot in FieldSlot::ALL {
            set.enable(slot, slot.default_label(), String::new());
        }
        set
    }

    pub fn get(&self, slot: FieldSlot) -> &UiField {
        &self.fields[slot.index()]
    }

    pub fn get_mut(&mut self, slot: FieldSlot) -> &mut UiField {
        &mut self.fields[slot.index()]
    }

    pub fn value(&self, slot: FieldSlot) -> &str {
        &self.get(slot).value
    }

    pub fn set_value(&mut self, slot: FieldSlot, value: impl Into<String>) {
        self.get_mut(slot).value = value.into();
    }

    pub fn enable(&mut self, slot: FieldSlot, label: impl Into<String>, value: impl Into<String>) {
        let field = self.get_mut(slot);
        field.label = label.into();
        field.value = value.into();
        field.enabled = true;
        field.read_only = false;
    }

    pub fn set_readonly(
        &mut self,
        slot: FieldSlot,
        label: impl Into<String>,
        value: impl Into<String>,
    ) {
        let field = self.get_mut(slot);
        field.label = label.into();
        field.value = value.into();
        field.enabled = true;
        field.read_only = true;
    }

    pub fn disable(&mut self, slot: FieldSlot, label: impl Into<String>) {
        *self.get_mut(slot) = UiField::disabled(label);
    }

    pub fn set_label(&mut self, slot: FieldSlot, label: impl Into<String>) {
        self.get_mut(slot).label = label.into();
    }

    pub fn enabled_count(&self, range: std::ops::Range<usize>) -> usize {
        self.fields[range]
            .iter()
            .filter(|field| field.enabled)
            .count()
    }

    pub fn assign_ui_values(&mut self, values: &[String; FIELD_COUNT]) {
        for (index, value) in values.iter().enumerate() {
            if self.fields[index].enabled && !self.fields[index].read_only {
                self.fields[index].value.clone_from(value);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomValueKind {
    Text = 0,
    Number = 1,
    Boolean = 2,
    Date = 3,
    Other = 4,
}

impl CustomValueKind {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Text => "文本",
            Self::Number => "数字",
            Self::Boolean => "是/否",
            Self::Date => "日期",
            Self::Other => "其他",
        }
    }

    pub const fn from_index(index: i32) -> Self {
        match index {
            1 => Self::Number,
            2 => Self::Boolean,
            3 => Self::Date,
            4 => Self::Other,
            _ => Self::Text,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CustomProperty {
    pub name: String,
    pub value: String,
    pub kind: CustomValueKind,
}

impl CustomProperty {
    pub fn new(name: impl Into<String>, value: impl Into<String>, kind: CustomValueKind) -> Self {
        Self {
            name: name.into(),
            value: value.into(),
            kind,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatKind {
    Docx,
    Xlsx,
    Pptx,
    Doc,
    Xls,
    Ppt,
    Pdf,
    Odt,
    Ods,
    Odp,
    Jpeg,
    Png,
    Tiff,
    Webp,
    Matroska,
    Audio,
    Unknown,
}

impl FormatKind {
    pub fn from_path(path: &Path) -> Self {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match extension.as_str() {
            "docx" | "docm" | "dotx" | "dotm" => Self::Docx,
            "xlsx" | "xlsm" | "xltx" | "xltm" | "xlsb" => Self::Xlsx,
            "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" => Self::Pptx,
            "doc" => Self::Doc,
            "xls" => Self::Xls,
            "ppt" => Self::Ppt,
            "pdf" => Self::Pdf,
            "odt" | "ott" => Self::Odt,
            "ods" | "ots" => Self::Ods,
            "odp" | "otp" => Self::Odp,
            "jpg" | "jpeg" | "jpe" | "jfif" => Self::Jpeg,
            "png" => Self::Png,
            "tif" | "tiff" => Self::Tiff,
            "webp" => Self::Webp,
            "mkv" | "mka" | "webm" => Self::Matroska,
            "mp3" | "flac" | "m4a" | "mp4" | "m4v" | "ogg" | "opus" | "wav" | "aiff" | "aif"
            | "aac" | "ape" | "wv" | "mpc" => Self::Audio,
            _ => Self::Unknown,
        }
    }

    pub const fn extension_code(self) -> &'static str {
        match self {
            Self::Docx => "DOCX",
            Self::Xlsx => "XLSX",
            Self::Pptx => "PPTX",
            Self::Doc => "DOC",
            Self::Xls => "XLS",
            Self::Ppt => "PPT",
            Self::Pdf => "PDF",
            Self::Odt => "ODT",
            Self::Ods => "ODS",
            Self::Odp => "ODP",
            Self::Jpeg => "JPEG",
            Self::Png => "PNG",
            Self::Tiff => "TIFF",
            Self::Webp => "WEBP",
            Self::Matroska => "MKV",
            Self::Audio => "MEDIA",
            Self::Unknown => "FILE",
        }
    }

    pub const fn type_label(self) -> &'static str {
        match self {
            Self::Docx => "Word 文档",
            Self::Xlsx => "Excel 工作簿",
            Self::Pptx => "PowerPoint 演示文稿",
            Self::Doc => "Word 97-2003 文档",
            Self::Xls => "Excel 97-2003 工作簿",
            Self::Ppt => "PowerPoint 97-2003 演示文稿",
            Self::Pdf => "PDF 文档",
            Self::Odt => "OpenDocument 文本文档",
            Self::Ods => "OpenDocument 电子表格",
            Self::Odp => "OpenDocument 演示文稿",
            Self::Jpeg => "JPEG 图像",
            Self::Png => "PNG 图像",
            Self::Tiff => "TIFF 图像",
            Self::Webp => "WebP 图像",
            Self::Matroska => "Matroska 媒体",
            Self::Audio => "音频 / 视频",
            Self::Unknown => "其他文件",
        }
    }

    pub const fn format_label(self) -> &'static str {
        match self {
            Self::Docx | Self::Xlsx | Self::Pptx => "OOXML",
            Self::Doc | Self::Xls | Self::Ppt => "OLE",
            Self::Pdf => "PDF",
            Self::Odt | Self::Ods | Self::Odp => "ODF",
            Self::Jpeg | Self::Png | Self::Tiff | Self::Webp => "EXIF / XMP",
            Self::Matroska => "Matroska tags",
            Self::Audio => "Media tags",
            Self::Unknown => "文件系统",
        }
    }

    pub const fn badge_text(self) -> &'static str {
        match self {
            Self::Docx | Self::Doc => "W",
            Self::Xlsx | Self::Xls => "X",
            Self::Pptx | Self::Ppt => "P",
            Self::Pdf => "PDF",
            Self::Odt | Self::Ods | Self::Odp => "O",
            Self::Jpeg => "J",
            Self::Png => "PNG",
            Self::Tiff => "T",
            Self::Webp => "W",
            Self::Matroska => "M",
            Self::Audio => "♪",
            Self::Unknown => "?",
        }
    }

    pub const fn badge_colors(self) -> ((u8, u8, u8), (u8, u8, u8), (u8, u8, u8)) {
        match self {
            Self::Docx | Self::Doc => ((13, 97, 223), (232, 242, 255), (188, 214, 255)),
            Self::Xlsx | Self::Xls => ((8, 115, 79), (231, 247, 240), (184, 225, 210)),
            Self::Pptx | Self::Ppt => ((194, 82, 33), (252, 238, 230), (241, 203, 185)),
            Self::Pdf => ((197, 34, 31), (253, 236, 234), (242, 192, 189)),
            Self::Odt => ((13, 97, 223), (232, 242, 255), (188, 214, 255)),
            Self::Ods => ((8, 115, 79), (231, 247, 240), (184, 225, 210)),
            Self::Odp => ((194, 82, 33), (252, 238, 230), (241, 203, 185)),
            Self::Jpeg | Self::Tiff | Self::Png | Self::Webp => {
                ((89, 63, 168), (244, 240, 255), (216, 205, 246))
            }
            Self::Matroska => ((38, 86, 115), (235, 247, 252), (184, 218, 232)),
            Self::Audio => ((99, 83, 132), (245, 242, 250), (223, 217, 236)),
            Self::Unknown => ((95, 107, 123), (242, 244, 247), (212, 219, 230)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct FileProperties {
    pub path: PathBuf,
    pub name: String,
    pub extension: String,
    pub format: FormatKind,
    pub size_display: String,
    pub size_detail: String,
    pub modified: Option<SystemTime>,
    pub modified_display: String,
    pub created_display: String,
    pub accessed_display: String,
    pub readonly: bool,
    pub hidden: bool,
    pub archive: bool,
}

impl FileProperties {
    pub fn from_path(path: &Path) -> std::io::Result<Self> {
        let metadata = std::fs::metadata(path)?;
        let format = FormatKind::from_path(path);
        let name = path
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_owned();
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();

        let modified = metadata.modified().ok();
        let created = metadata.created().ok();
        let accessed = metadata.accessed().ok();
        let (readonly, hidden, archive) = super::filesystem::read_attributes(path).unwrap_or((
            metadata.permissions().readonly(),
            false,
            false,
        ));

        Ok(Self {
            path: path.to_path_buf(),
            name,
            extension,
            format,
            size_display: format_file_size(metadata.len()),
            size_detail: format!(
                "{}（{} 字节）",
                format_file_size(metadata.len()),
                metadata.len()
            ),
            modified,
            modified_display: modified
                .map(format_full_datetime)
                .unwrap_or_else(|| "未知".into()),
            created_display: created
                .map(format_full_datetime)
                .unwrap_or_else(|| "未知".into()),
            accessed_display: accessed
                .map(format_full_datetime)
                .unwrap_or_else(|| "未知".into()),
            readonly,
            hidden,
            archive,
        })
    }

    pub fn path_display(&self) -> String {
        self.path.display().to_string()
    }

    pub fn format_detail(&self) -> String {
        let ext = if self.extension.is_empty() {
            String::new()
        } else {
            format!(" (.{})", self.extension)
        };
        format!("{}{}", self.format.type_label(), ext)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FileAttributes {
    pub readonly: bool,
    pub hidden: bool,
    pub archive: bool,
}

#[derive(Clone, Debug)]
pub struct WriteNotice {
    pub message: String,
    pub confirmation_required: bool,
}

#[derive(Clone, Debug)]
pub struct LoadedDocument {
    pub format: FormatKind,
    pub file: FileProperties,
    pub fields: FieldSet,
    pub custom: Vec<CustomProperty>,
    pub custom_enabled: bool,
    pub metadata_editable: bool,
    pub read_only_reason: Option<String>,
    pub warning: Option<String>,
    pub write_notice: Option<WriteNotice>,
}

impl LoadedDocument {
    pub fn requires_write_confirmation(&self) -> bool {
        self.write_notice
            .as_ref()
            .is_some_and(|notice| notice.confirmation_required)
    }

    #[cfg(test)]
    pub fn file_attributes(&self) -> FileAttributes {
        FileAttributes {
            readonly: self.file.readonly,
            hidden: self.file.hidden,
            archive: self.file.archive,
        }
    }

    pub fn modified_compact(&self) -> String {
        self.file
            .modified
            .map(|time| {
                let local: DateTime<Local> = time.into();
                local.format("%m月%d日").to_string()
            })
            .unwrap_or_else(|| "未知".into())
    }
}

#[derive(Clone, Debug)]
pub struct FormatReadResult {
    pub fields: FieldSet,
    pub custom: Vec<CustomProperty>,
    pub custom_enabled: bool,
    pub editable: bool,
    pub read_only_reason: Option<String>,
    pub warning: Option<String>,
    pub write_notice: Option<WriteNotice>,
}
