use std::path::Path;

use anyhow::{Context, Result, anyhow};
use lofty::config::WriteOptions;
use lofty::file::TaggedFileExt;
use lofty::prelude::{Accessor, TagExt};
use lofty::tag::{ItemKey, Tag};

use super::atomic::SaveOutput;
use super::model::{FieldSet, FieldSlot, FormatKind, FormatReadResult};

fn item_text(tag: &Tag, key: ItemKey) -> String {
    tag.get_string(key).unwrap_or_default().to_string()
}

fn accessor_text(value: Option<std::borrow::Cow<'_, str>>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

pub fn read(path: &Path, _format: FormatKind) -> Result<FormatReadResult> {
    let tagged = match lofty::read_from_path(path) {
        Ok(tagged) => tagged,
        Err(error) => {
            let mut fields = FieldSet::default();
            fields.disable(FieldSlot::Category, "流派");
            return Ok(FormatReadResult {
                write_notice: None,
                fields,
                custom: Vec::new(),
                custom_enabled: false,
                editable: false,
                read_only_reason: Some(
                    "媒体标签无法解析，当前仅显示文件系统属性；该格式或编码可能暂不受支持。".into(),
                ),
                warning: Some(format!("媒体标签读取失败：{error}")),
            });
        }
    };

    let mut fields = FieldSet::document_standard();
    if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
        fields.set_value(FieldSlot::Title, accessor_text(tag.title()));
        fields.set_label(FieldSlot::Subject, "专辑");
        fields.set_value(FieldSlot::Subject, accessor_text(tag.album()));
        fields.set_value(FieldSlot::Author, accessor_text(tag.artist()));
        fields.set_value(FieldSlot::Category, accessor_text(tag.genre()));
        fields.set_value(FieldSlot::Comments, accessor_text(tag.comment()));
        fields.disable(FieldSlot::Keywords, "标签");

        fields.set_label(FieldSlot::Actor, "专辑艺术家");
        fields.set_value(FieldSlot::Actor, item_text(tag, ItemKey::AlbumArtist));
        fields.set_label(FieldSlot::Version, "曲目");
        fields.set_value(
            FieldSlot::Version,
            tag.track()
                .map(|value| value.to_string())
                .unwrap_or_default(),
        );
        fields.set_label(FieldSlot::Created, "年份");
        let year = tag
            .get_string(ItemKey::Year)
            .or_else(|| tag.get_string(ItemKey::RecordingDate))
            .unwrap_or_default()
            .to_string();
        fields.set_value(FieldSlot::Created, year);
        fields.disable(FieldSlot::Modified, "文件修改时间");

        fields.set_value(FieldSlot::Extended1, item_text(tag, ItemKey::Composer));
        fields.set_label(FieldSlot::Extended1, "作曲");
        fields.set_value(
            FieldSlot::Extended2,
            tag.disk()
                .map(|value| value.to_string())
                .unwrap_or_default(),
        );
        fields.set_label(FieldSlot::Extended2, "碟号");
        fields.set_value(FieldSlot::Status, item_text(tag, ItemKey::Lyricist));
        fields.set_label(FieldSlot::Status, "作词");
        fields.set_value(FieldSlot::Language, item_text(tag, ItemKey::Language));
        fields.set_label(FieldSlot::Language, "语言");
        let publisher = tag
            .get_string(ItemKey::Publisher)
            .or_else(|| tag.get_string(ItemKey::Label))
            .unwrap_or_default()
            .to_string();
        fields.set_value(FieldSlot::Extended3, publisher);
        fields.set_label(FieldSlot::Extended3, "发行方");
        fields.set_value(FieldSlot::Link, item_text(tag, ItemKey::AudioSourceUrl));
        fields.set_label(FieldSlot::Link, "来源链接");
    } else {
        fields.set_label(FieldSlot::Subject, "专辑");
        fields.set_label(FieldSlot::Category, "流派");
        fields.disable(FieldSlot::Keywords, "标签");
        fields.set_label(FieldSlot::Actor, "专辑艺术家");
        fields.set_label(FieldSlot::Version, "曲目");
        fields.set_label(FieldSlot::Created, "年份");
        fields.disable(FieldSlot::Modified, "文件修改时间");
        fields.set_label(FieldSlot::Extended1, "作曲");
        fields.set_label(FieldSlot::Extended2, "碟号");
        fields.set_label(FieldSlot::Status, "作词");
        fields.set_label(FieldSlot::Language, "语言");
        fields.set_label(FieldSlot::Extended3, "发行方");
        fields.set_label(FieldSlot::Link, "来源链接");
    }

    Ok(FormatReadResult {
        write_notice: None,
        fields,
        custom: Vec::new(),
        custom_enabled: false,
        editable: true,
        read_only_reason: None,
        warning: None,
    })
}

fn set_item_text(tag: &mut Tag, key: ItemKey, value: &str) {
    let value = value.trim();
    if value.is_empty() {
        tag.remove_key(key);
    } else {
        tag.insert_text(key, value.to_string());
    }
}

fn parse_number(value: &str, label: &str) -> Result<Option<u32>> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    let parsed = value
        .trim()
        .parse::<u32>()
        .with_context(|| format!("{label}必须是整数"))?;
    Ok(Some(parsed))
}

pub fn save(work_path: &Path, _output_path: &Path, fields: &FieldSet) -> Result<SaveOutput> {
    let mut tagged = lofty::read_from_path(work_path).context("无法读取媒体标签")?;
    let primary_tag_type = tagged.primary_tag_type();
    if tagged.primary_tag().is_none() {
        tagged.insert_tag(Tag::new(primary_tag_type));
    }
    let tag = tagged
        .primary_tag_mut()
        .ok_or_else(|| anyhow!("该媒体格式不支持写入主标签"))?;

    let title = fields.value(FieldSlot::Title).trim();
    if title.is_empty() {
        tag.remove_title();
    } else {
        tag.set_title(title.to_string());
    }
    let album = fields.value(FieldSlot::Subject).trim();
    if album.is_empty() {
        tag.remove_album();
    } else {
        tag.set_album(album.to_string());
    }
    let artist = fields.value(FieldSlot::Author).trim();
    if artist.is_empty() {
        tag.remove_artist();
    } else {
        tag.set_artist(artist.to_string());
    }
    let genre = fields.value(FieldSlot::Category).trim();
    if genre.is_empty() {
        tag.remove_genre();
    } else {
        tag.set_genre(genre.to_string());
    }
    let comment = fields.value(FieldSlot::Comments).trim();
    if comment.is_empty() {
        tag.remove_comment();
    } else {
        tag.set_comment(comment.to_string());
    }

    set_item_text(tag, ItemKey::AlbumArtist, fields.value(FieldSlot::Actor));
    match parse_number(fields.value(FieldSlot::Version), "曲目")? {
        Some(value) => tag.set_track(value),
        None => tag.remove_track(),
    }
    set_item_text(
        tag,
        ItemKey::RecordingDate,
        fields.value(FieldSlot::Created),
    );
    set_item_text(tag, ItemKey::Composer, fields.value(FieldSlot::Extended1));
    match parse_number(fields.value(FieldSlot::Extended2), "碟号")? {
        Some(value) => tag.set_disk(value),
        None => tag.remove_disk(),
    }
    set_item_text(tag, ItemKey::Lyricist, fields.value(FieldSlot::Status));
    set_item_text(tag, ItemKey::Language, fields.value(FieldSlot::Language));
    set_item_text(tag, ItemKey::Publisher, fields.value(FieldSlot::Extended3));
    set_item_text(tag, ItemKey::AudioSourceUrl, fields.value(FieldSlot::Link));

    tag.save_to_path(work_path, WriteOptions::new())
        .context("写入媒体标签失败")?;
    Ok(SaveOutput::ModifiedCopy)
}
