use std::fs::{File, OpenOptions};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};

use super::atomic::SaveOutput;
use super::model::{FieldSet, FieldSlot, FormatKind, FormatReadResult};

const ID_EBML: u32 = 0x1A45_DFA3;
const ID_DOCTYPE: u32 = 0x4282;
const ID_SEGMENT: u32 = 0x1853_8067;
const ID_SEEK_HEAD: u32 = 0x114D_9B74;
const ID_SEEK: u32 = 0x4DBB;
const ID_SEEK_ID: u32 = 0x53AB;
const ID_SEEK_POSITION: u32 = 0x53AC;
const ID_INFO: u32 = 0x1549_A966;
const ID_TITLE: u32 = 0x7BA9;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_UID: u32 = 0x73C5;
const ID_TRACK_TYPE: u32 = 0x83;
const ID_TRACK_NAME: u32 = 0x536E;
const ID_TAGS: u32 = 0x1254_C367;
const ID_TAG: u32 = 0x7373;
const ID_TARGETS: u32 = 0x63C0;
const ID_TAG_TRACK_UID: u32 = 0x63C5;
const ID_TAG_EDITION_UID: u32 = 0x63C9;
const ID_TAG_CHAPTER_UID: u32 = 0x63C4;
const ID_TAG_ATTACHMENT_UID: u32 = 0x63C6;
const ID_SIMPLE_TAG: u32 = 0x67C8;
const ID_TAG_NAME: u32 = 0x45A3;
const ID_TAG_STRING: u32 = 0x4487;
const ID_CRC32: u32 = 0xBF;

const MAX_DOCUMENT_HEADER: u64 = 4 * 1024 * 1024;
const MAX_INFO_SIZE: u64 = 4 * 1024 * 1024;
const MAX_TRACKS_SIZE: u64 = 16 * 1024 * 1024;
const MAX_TAGS_SIZE: u64 = 16 * 1024 * 1024;
const MAX_SEEK_HEAD_SIZE: u64 = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
struct TagSpec {
    slot: FieldSlot,
    label: &'static str,
    canonical: &'static str,
    aliases: &'static [&'static str],
}

const TAG_SPECS: &[TagSpec] = &[
    TagSpec {
        slot: FieldSlot::Title,
        label: "标题",
        canonical: "TITLE",
        aliases: &["TITLE"],
    },
    TagSpec {
        slot: FieldSlot::Subject,
        label: "专辑",
        canonical: "ALBUM",
        aliases: &["ALBUM"],
    },
    TagSpec {
        slot: FieldSlot::Author,
        label: "作者",
        canonical: "ARTIST",
        aliases: &["ARTIST"],
    },
    TagSpec {
        slot: FieldSlot::Category,
        label: "流派",
        canonical: "GENRE",
        aliases: &["GENRE"],
    },
    TagSpec {
        slot: FieldSlot::Keywords,
        label: "关键词",
        canonical: "KEYWORDS",
        aliases: &["KEYWORDS"],
    },
    TagSpec {
        slot: FieldSlot::Comments,
        label: "备注",
        canonical: "COMMENT",
        aliases: &["COMMENT", "DESCRIPTION"],
    },
    TagSpec {
        slot: FieldSlot::Actor,
        label: "专辑艺术家",
        canonical: "ALBUM_ARTIST",
        aliases: &["ALBUM_ARTIST"],
    },
    TagSpec {
        slot: FieldSlot::Version,
        label: "曲目",
        canonical: "PART_NUMBER",
        aliases: &["PART_NUMBER", "TRACKNUMBER", "TRACK"],
    },
    TagSpec {
        slot: FieldSlot::Created,
        label: "日期",
        canonical: "DATE_RELEASED",
        aliases: &["DATE_RELEASED", "DATE", "DATE_RECORDED"],
    },
    TagSpec {
        slot: FieldSlot::Extended1,
        label: "作曲",
        canonical: "COMPOSER",
        aliases: &["COMPOSER"],
    },
    TagSpec {
        slot: FieldSlot::Extended2,
        label: "碟号",
        canonical: "DISC",
        aliases: &["DISC", "DISC_NUMBER"],
    },
    TagSpec {
        slot: FieldSlot::Status,
        label: "作词",
        canonical: "LYRICIST",
        aliases: &["LYRICIST"],
    },
    TagSpec {
        slot: FieldSlot::Language,
        label: "语言",
        canonical: "LANGUAGE",
        aliases: &["LANGUAGE"],
    },
    TagSpec {
        slot: FieldSlot::Extended3,
        label: "发行方",
        canonical: "PUBLISHER",
        aliases: &["PUBLISHER"],
    },
    TagSpec {
        slot: FieldSlot::Link,
        label: "来源链接",
        canonical: "URL",
        aliases: &["URL", "SOURCE"],
    },
];

#[derive(Clone, Copy, Debug)]
struct Element {
    id: u32,
    start: u64,
    id_len: u8,
    size_len: u8,
    size: Option<u64>,
    data_start: u64,
    end: u64,
}

impl Element {
    fn data_len(self) -> u64 {
        self.size
            .unwrap_or(self.end.saturating_sub(self.data_start))
    }

    fn total_len(self) -> u64 {
        self.end.saturating_sub(self.start)
    }

    fn size_offset(self) -> u64 {
        self.start + u64::from(self.id_len)
    }
}

fn vint_length(first: u8) -> Result<u8> {
    if first == 0 {
        bail!("EBML 变长整数以零字节开头");
    }
    Ok(first.leading_zeros() as u8 + 1)
}

fn read_element<R: Read + Seek>(reader: &mut R, start: u64, limit: u64) -> Result<Element> {
    if start >= limit {
        bail!("EBML 元素位置超出容器范围");
    }

    reader.seek(SeekFrom::Start(start))?;
    let mut first = [0u8; 1];
    reader.read_exact(&mut first)?;
    let id_len = vint_length(first[0])?;
    if id_len > 4 || start + u64::from(id_len) > limit {
        bail!("EBML 元素 ID 无效");
    }

    let mut id_bytes = vec![0u8; id_len as usize];
    id_bytes[0] = first[0];
    reader.read_exact(&mut id_bytes[1..])?;
    let id = decode_id(&id_bytes)?;

    let mut size_first = [0u8; 1];
    reader.read_exact(&mut size_first)?;
    let size_len = vint_length(size_first[0])?;
    let header_end = start + u64::from(id_len) + u64::from(size_len);
    if header_end > limit {
        bail!("EBML 元素头超出文件范围");
    }

    let mut size_bytes = vec![0u8; size_len as usize];
    size_bytes[0] = size_first[0];
    reader.read_exact(&mut size_bytes[1..])?;
    let raw_size = decode_vint_value(&size_bytes);
    let unknown_size = raw_size == max_vint_value(size_len);
    let data_start = header_end;
    let end = if unknown_size {
        limit
    } else {
        data_start
            .checked_add(raw_size)
            .ok_or_else(|| anyhow!("EBML 元素尺寸溢出"))?
    };
    if end > limit {
        bail!("EBML 元素数据超出容器范围");
    }

    Ok(Element {
        id,
        start,
        id_len,
        size_len,
        size: (!unknown_size).then_some(raw_size),
        data_start,
        end,
    })
}

fn decode_id(bytes: &[u8]) -> Result<u32> {
    if bytes.is_empty() || bytes.len() > 4 {
        bail!("EBML ID 长度无效");
    }
    let expected = vint_length(bytes[0])?;
    if expected as usize != bytes.len() {
        bail!("EBML ID 变长字段长度不一致");
    }
    Ok(bytes
        .iter()
        .fold(0u32, |value, byte| (value << 8) | u32::from(*byte)))
}

fn decode_vint_value(bytes: &[u8]) -> u64 {
    if bytes.is_empty() {
        return 0;
    }
    let mask = if bytes.len() >= 8 {
        0
    } else {
        0xFFu8 >> bytes.len()
    };
    let mut value = u64::from(bytes[0] & mask);
    for byte in &bytes[1..] {
        value = (value << 8) | u64::from(*byte);
    }
    value
}

fn max_vint_value(len: u8) -> u64 {
    (1u64 << (7 * len)) - 1
}

fn read_region<R: Read + Seek>(reader: &mut R, offset: u64, length: u64) -> Result<Vec<u8>> {
    if length > usize::MAX as u64 {
        bail!("EBML 元数据块过大");
    }
    reader.seek(SeekFrom::Start(offset))?;
    let mut data = vec![0u8; length as usize];
    reader.read_exact(&mut data)?;
    Ok(data)
}

fn read_element_data<R: Read + Seek>(reader: &mut R, element: Element) -> Result<Vec<u8>> {
    read_region(reader, element.data_start, element.data_len())
}

fn read_limited_element_data<R: Read + Seek>(
    reader: &mut R,
    element: Element,
    limit: u64,
    label: &str,
) -> Result<Vec<u8>> {
    if element.size.is_none() {
        bail!("{label} 使用未知尺寸，无法安全处理");
    }
    if element.data_len() > limit {
        bail!("{label} 超过 {} MiB 限制", limit / 1024 / 1024);
    }
    read_element_data(reader, element)
}

fn scan_elements<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
) -> Result<(Vec<Element>, Option<String>)> {
    let mut elements = Vec::new();
    let mut offset = start;
    while offset < end {
        let element = read_element(reader, offset, end)?;
        elements.push(element);
        if element.size.is_none() {
            return Ok((elements, Some("包含未知尺寸的 EBML 元素".into())));
        }
        if element.end <= offset {
            bail!("EBML 元素没有向前推进");
        }
        offset = element.end;
    }
    Ok((elements, None))
}

fn scan_slice_elements(data: &[u8]) -> Result<(Vec<Element>, Option<String>)> {
    let mut cursor = Cursor::new(data);
    scan_elements(&mut cursor, 0, data.len() as u64)
}

fn decode_string(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_end_matches('\0')
        .to_string()
}

fn decode_uint(bytes: &[u8]) -> Result<u64> {
    if bytes.len() > 8 {
        bail!("EBML 无符号整数超过 8 字节");
    }
    Ok(bytes
        .iter()
        .fold(0u64, |value, byte| (value << 8) | u64::from(*byte)))
}

fn encode_id(id: u32) -> Vec<u8> {
    let bytes = id.to_be_bytes();
    let first = bytes
        .iter()
        .position(|byte| *byte != 0)
        .unwrap_or(bytes.len() - 1);
    bytes[first..].to_vec()
}

fn encode_vint_width(value: u64, width: u8) -> Result<Vec<u8>> {
    if width == 0 || width > 8 {
        bail!("EBML VINT 宽度无效");
    }
    if value >= max_vint_value(width) {
        bail!("EBML VINT 无法以原宽度编码新数值");
    }
    let mut bytes = vec![0u8; width as usize];
    let mut remaining = value;
    for index in (0..width as usize).rev() {
        bytes[index] = (remaining & 0xFF) as u8;
        remaining >>= 8;
    }
    bytes[0] |= 1 << (8 - width);
    Ok(bytes)
}

fn encode_vint(value: u64) -> Result<Vec<u8>> {
    for width in 1..=8 {
        if value < max_vint_value(width) {
            return encode_vint_width(value, width);
        }
    }
    bail!("EBML VINT 数值过大")
}

fn encode_element(id: u32, data: &[u8]) -> Result<Vec<u8>> {
    let mut bytes = encode_id(id);
    bytes.extend(encode_vint(data.len() as u64)?);
    bytes.extend_from_slice(data);
    Ok(bytes)
}

fn encode_string_element(id: u32, value: &str) -> Result<Vec<u8>> {
    encode_element(id, value.as_bytes())
}

fn encode_void(total_len: u64) -> Result<Vec<u8>> {
    if total_len < 2 {
        bail!("无法创建少于 2 字节的 EBML Void");
    }
    for width in 1..=8u8 {
        let Some(data_len) = total_len.checked_sub(1 + u64::from(width)) else {
            continue;
        };
        if data_len >= max_vint_value(width) {
            continue;
        }
        let mut bytes = vec![0xEC];
        bytes.extend(encode_vint_width(data_len, width)?);
        bytes.resize(total_len as usize, 0);
        return Ok(bytes);
    }
    bail!("无法创建与原 Tags 等长的 EBML Void")
}

pub(crate) fn has_magic(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3])
}

#[derive(Clone, Debug, Default)]
struct TagsBundle {
    entries: Vec<TagsEntry>,
    has_crc: bool,
}

impl TagsBundle {
    fn tag_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| matches!(entry, TagsEntry::Tag(_)))
            .count()
    }

    fn tag(&self, index: usize) -> Option<&TagRecord> {
        self.entries
            .iter()
            .filter_map(|entry| match entry {
                TagsEntry::Tag(tag) => Some(tag),
                TagsEntry::Raw(_) => None,
            })
            .nth(index)
    }

    fn selected_tag(&self, preferred_track_uid: Option<u64>) -> Option<usize> {
        for index in 0..self.tag_count() {
            if let Some(tag) = self.tag(index)
                && tag.is_global()
                && tag.has_common_tags()
            {
                return Some(index);
            }
        }
        if let Some(track_uid) = preferred_track_uid {
            for index in 0..self.tag_count() {
                if let Some(tag) = self.tag(index)
                    && tag.matches_track(track_uid)
                    && tag.has_common_tags()
                {
                    return Some(index);
                }
            }
        }
        for index in 0..self.tag_count() {
            if let Some(tag) = self.tag(index)
                && tag.is_global()
                && tag.has_simple_tags()
            {
                return Some(index);
            }
        }
        if let Some(track_uid) = preferred_track_uid {
            for index in 0..self.tag_count() {
                if let Some(tag) = self.tag(index)
                    && tag.matches_track(track_uid)
                    && tag.has_simple_tags()
                {
                    return Some(index);
                }
            }
        }
        (0..self.tag_count()).find(|&index| self.tag(index).is_some_and(TagRecord::is_global))
    }

    fn serialize(&self, selected: usize, updates: &[FieldUpdate]) -> Result<Vec<u8>> {
        let mut body = Vec::new();
        let mut tag_index = 0usize;
        for entry in &self.entries {
            match entry {
                TagsEntry::Raw(raw) => body.extend_from_slice(raw),
                TagsEntry::Tag(tag) => {
                    if tag_index == selected {
                        body.extend(tag.serialize_updated(updates)?);
                    } else {
                        body.extend_from_slice(&tag.raw);
                    }
                    tag_index += 1;
                }
            }
        }
        if self.has_crc {
            let checksum = crc32fast::hash(&body).to_be_bytes();
            body = encode_element(ID_CRC32, &checksum)?
                .into_iter()
                .chain(body)
                .collect();
        }
        encode_element(ID_TAGS, &body)
    }
}

#[derive(Clone, Debug)]
enum TagsEntry {
    Tag(TagRecord),
    Raw(Vec<u8>),
}

#[derive(Clone, Debug)]
struct TagRecord {
    raw: Vec<u8>,
    children: Vec<TagChild>,
    targets: TagTargets,
    has_crc: bool,
}

impl TagRecord {
    fn new_global() -> Result<Self> {
        let targets = encode_element(ID_TARGETS, &[])?;
        let children = vec![TagChild::Raw(targets.clone())];
        Ok(Self {
            raw: encode_element(ID_TAG, &targets)?,
            children,
            targets: TagTargets::default(),
            has_crc: false,
        })
    }

    fn has_simple_tags(&self) -> bool {
        self.children
            .iter()
            .any(|child| matches!(child, TagChild::Simple(_)))
    }

    fn has_common_tags(&self) -> bool {
        self.children.iter().any(|child| match child {
            TagChild::Simple(simple) => TAG_SPECS
                .iter()
                .any(|spec| simple.matches_any(spec.aliases)),
            TagChild::Raw(_) => false,
        })
    }

    fn is_global(&self) -> bool {
        !self.targets.has_uid()
    }

    fn matches_track(&self, track_uid: u64) -> bool {
        self.targets.track_uids.contains(&track_uid)
    }

    fn find_value(&self, aliases: &[&str]) -> Option<String> {
        self.children.iter().find_map(|child| match child {
            TagChild::Simple(tag) if aliases.iter().any(|alias| tag.name_matches(alias)) => {
                Some(tag.value().unwrap_or_default())
            }
            _ => None,
        })
    }

    fn serialize_updated(&self, updates: &[FieldUpdate]) -> Result<Vec<u8>> {
        let mut body = Vec::new();
        let mut seen = vec![false; TAG_SPECS.len()];
        for child in &self.children {
            match child {
                TagChild::Raw(raw) => body.extend_from_slice(raw),
                TagChild::Simple(simple) => {
                    let spec_index = TAG_SPECS
                        .iter()
                        .position(|spec| simple.matches_any(spec.aliases));
                    let Some(spec_index) = spec_index else {
                        body.extend_from_slice(&simple.raw);
                        continue;
                    };
                    if seen[spec_index] {
                        continue;
                    }
                    let update = &updates[spec_index];
                    if update.value.is_empty() && !update.keep_empty {
                        continue;
                    }
                    seen[spec_index] = true;
                    if simple.value().as_deref() == Some(update.value.as_str()) {
                        body.extend_from_slice(&simple.raw);
                    } else {
                        body.extend(simple.serialize_with_value(&update.value)?);
                    }
                }
            }
        }

        for (index, spec) in TAG_SPECS.iter().enumerate() {
            let update = &updates[index];
            if seen[index] || (update.value.is_empty() && !update.keep_empty) {
                continue;
            }
            body.extend(new_simple_tag(spec.canonical, &update.value)?);
        }
        encode_element(ID_TAG, &body)
    }
}

#[derive(Clone, Debug)]
enum TagChild {
    Simple(SimpleTagRecord),
    Raw(Vec<u8>),
}

#[derive(Clone, Debug, Default)]
struct TagTargets {
    track_uids: Vec<u64>,
    other_uid: bool,
}

impl TagTargets {
    fn has_uid(&self) -> bool {
        !self.track_uids.is_empty() || self.other_uid
    }
}

#[derive(Clone, Debug)]
struct SimpleTagRecord {
    raw: Vec<u8>,
    name: String,
    children: Vec<SimpleTagChild>,
    has_crc: bool,
}

impl SimpleTagRecord {
    fn name_matches(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }

    fn matches_any(&self, aliases: &[&str]) -> bool {
        aliases.iter().any(|alias| self.name_matches(alias))
    }

    fn value(&self) -> Option<String> {
        self.children.iter().find_map(|child| match child {
            SimpleTagChild::String(raw) => {
                let element = scan_slice_elements(raw).ok()?.0.first().copied()?;
                Some(decode_string(
                    &raw[element.data_start as usize..element.end as usize],
                ))
            }
            SimpleTagChild::Raw(_) => None,
        })
    }

    fn serialize_with_value(&self, value: &str) -> Result<Vec<u8>> {
        let mut body = Vec::new();
        let mut replaced = false;
        for child in &self.children {
            match child {
                SimpleTagChild::String(_) if !replaced => {
                    body.extend(encode_string_element(ID_TAG_STRING, value)?);
                    replaced = true;
                }
                SimpleTagChild::String(_) => {}
                SimpleTagChild::Raw(raw) => body.extend_from_slice(raw),
            }
        }
        if !replaced {
            body.extend(encode_string_element(ID_TAG_STRING, value)?);
        }
        encode_element(ID_SIMPLE_TAG, &body)
    }
}

#[derive(Clone, Debug)]
enum SimpleTagChild {
    String(Vec<u8>),
    Raw(Vec<u8>),
}

#[derive(Clone, Debug)]
struct FieldUpdate {
    value: String,
    keep_empty: bool,
}

#[derive(Clone, Debug)]
struct SeekPatch {
    offset: u64,
    width: u8,
}

#[derive(Clone, Debug)]
struct SeekCrcRegion {
    crc_offset: u64,
    range_offset: u64,
    range_len: u64,
}

#[derive(Clone, Debug)]
struct SeekCrcPatch {
    crc_offset: u64,
    range_offset: u64,
    range_len: u64,
}

#[derive(Clone, Debug)]
struct Layout {
    file_len: u64,
    segment: Element,
    tags: Vec<Element>,
    seek_patches: Vec<SeekPatch>,
    seek_crcs: Vec<SeekCrcPatch>,
}

#[derive(Clone, Debug)]
struct Inspection {
    fields: FieldSet,
    title_fallback: String,
    tags: TagsBundle,
    selected_tag: Option<usize>,
    layout: Layout,
    read_only_reason: Option<String>,
}

fn max_uint_width(width: u8) -> u64 {
    if width == 0 {
        0
    } else if width >= 8 {
        u64::MAX
    } else {
        (1u64 << (8 * width)) - 1
    }
}

fn new_simple_tag(name: &str, value: &str) -> Result<Vec<u8>> {
    let mut body = encode_string_element(ID_TAG_NAME, name)?;
    body.extend(encode_string_element(ID_TAG_STRING, value)?);
    encode_element(ID_SIMPLE_TAG, &body)
}

fn parse_targets(data: &[u8]) -> Result<TagTargets> {
    let (elements, _) = scan_slice_elements(data)?;
    let mut targets = TagTargets::default();
    for element in elements {
        match element.id {
            ID_TAG_TRACK_UID => targets.track_uids.push(decode_uint(
                &data[element.data_start as usize..element.end as usize],
            )?),
            ID_TAG_EDITION_UID | ID_TAG_CHAPTER_UID | ID_TAG_ATTACHMENT_UID => {
                targets.other_uid = true;
            }
            _ => {}
        }
    }
    Ok(targets)
}

fn parse_simple_tag(raw: &[u8], data: &[u8]) -> Result<SimpleTagRecord> {
    let (elements, _) = scan_slice_elements(data)?;
    let prefix = raw.len().saturating_sub(data.len());
    let mut name = String::new();
    let mut children = Vec::new();
    let mut has_crc = false;
    for element in elements {
        let child_raw =
            raw[prefix + element.start as usize..prefix + element.end as usize].to_vec();
        match element.id {
            ID_TAG_NAME => {
                if name.is_empty() {
                    name = decode_string(&data[element.data_start as usize..element.end as usize]);
                }
                children.push(SimpleTagChild::Raw(child_raw));
            }
            ID_TAG_STRING => children.push(SimpleTagChild::String(child_raw)),
            ID_CRC32 => has_crc = true,
            _ => children.push(SimpleTagChild::Raw(child_raw)),
        }
    }
    Ok(SimpleTagRecord {
        raw: raw.to_vec(),
        name,
        children,
        has_crc,
    })
}

fn parse_tag(raw: &[u8], data: &[u8]) -> Result<TagRecord> {
    let (elements, _) = scan_slice_elements(data)?;
    let prefix = raw.len().saturating_sub(data.len());
    let mut children = Vec::new();
    let mut targets = TagTargets::default();
    let mut has_crc = false;
    for element in elements {
        let child_raw =
            raw[prefix + element.start as usize..prefix + element.end as usize].to_vec();
        if element.id == ID_SIMPLE_TAG {
            let simple = parse_simple_tag(
                &child_raw,
                &data[element.data_start as usize..element.end as usize],
            )?;
            has_crc |= simple.has_crc;
            children.push(TagChild::Simple(simple));
        } else {
            if element.id == ID_TARGETS {
                let parsed =
                    parse_targets(&data[element.data_start as usize..element.end as usize])?;
                targets.track_uids.extend(parsed.track_uids);
                targets.other_uid |= parsed.other_uid;
            }
            if element.id == ID_CRC32 {
                has_crc = true;
            }
            children.push(TagChild::Raw(child_raw));
        }
    }
    Ok(TagRecord {
        raw: raw.to_vec(),
        children,
        targets,
        has_crc,
    })
}

fn parse_tags_element(data: &[u8]) -> Result<(Vec<TagsEntry>, bool, bool)> {
    let (elements, _) = scan_slice_elements(data)?;
    let mut entries = Vec::new();
    let mut container_crc = false;
    let mut unsafe_crc = false;
    for element in elements {
        let raw = data[element.start as usize..element.end as usize].to_vec();
        if element.id == ID_TAG {
            let tag = parse_tag(
                &raw,
                &data[element.data_start as usize..element.end as usize],
            )?;
            unsafe_crc |= tag.has_crc;
            entries.push(TagsEntry::Tag(tag));
        } else if element.id == ID_CRC32 {
            container_crc = true;
        } else {
            entries.push(TagsEntry::Raw(raw));
        }
    }
    Ok((entries, container_crc, unsafe_crc))
}

fn read_doctype<R: Read + Seek>(reader: &mut R, file_len: u64) -> Result<Element> {
    let header = read_element(reader, 0, file_len)?;
    if header.id != ID_EBML {
        bail!("文件不以 EBML Header 开头");
    }
    let data = read_limited_element_data(reader, header, MAX_DOCUMENT_HEADER, "EBML Header")?;
    let (elements, _) = scan_slice_elements(&data)?;
    let doctype = elements
        .into_iter()
        .find(|element| element.id == ID_DOCTYPE)
        .map(|element| {
            decode_string(&data[element.data_start as usize..element.end as usize])
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    if doctype != "matroska" && doctype != "webm" {
        bail!("EBML DocType 不是 matroska 或 webm");
    }
    Ok(header)
}

fn parse_seek_head(data: &[u8]) -> Result<(Vec<SeekPatch>, Option<SeekCrcRegion>, Option<String>)> {
    let (elements, unknown_reason) = scan_slice_elements(data)?;
    let mut patches = Vec::new();
    let mut crc_region = None;
    let mut reason = unknown_reason;
    for element in elements {
        if element.id == ID_CRC32 {
            if element.data_len() != 4 {
                reason = Some("SeekHead 的 CRC-32 字段长度无效".into());
            } else {
                crc_region = Some(SeekCrcRegion {
                    crc_offset: element.data_start,
                    range_offset: element.end,
                    range_len: data.len() as u64 - element.end,
                });
            }
            continue;
        }
        if element.id != ID_SEEK {
            continue;
        }
        let seek_data = &data[element.data_start as usize..element.end as usize];
        let (seek_elements, seek_unknown) = scan_slice_elements(seek_data)?;
        if seek_unknown.is_some() {
            reason = seek_unknown;
            continue;
        }
        let mut seek_id = None;
        let mut seek_position = None;
        for child in seek_elements {
            match child.id {
                ID_SEEK_ID => {
                    seek_id =
                        decode_id(&seek_data[child.data_start as usize..child.end as usize]).ok();
                }
                ID_SEEK_POSITION => {
                    seek_position = Some((child.data_start, child.data_len()));
                }
                ID_CRC32 => reason = Some("Seek 子元素包含 CRC-32".into()),
                _ => {}
            }
        }
        if seek_id == Some(ID_TAGS) {
            let (relative_offset, width) =
                seek_position.ok_or_else(|| anyhow!("指向 Tags 的 Seek 缺少 SeekPosition"))?;
            if width == 0 || width > 8 {
                bail!("Tags 的 SeekPosition 宽度不受支持");
            }
            patches.push(SeekPatch {
                offset: element.data_start + relative_offset,
                width: width as u8,
            });
        }
    }
    Ok((patches, crc_region, reason))
}

fn read_info_title<R: Read + Seek>(
    reader: &mut R,
    elements: &[Element],
) -> Result<(String, Option<String>)> {
    let mut title = String::new();
    let mut reason = None;
    for element in elements
        .iter()
        .copied()
        .filter(|element| element.id == ID_INFO)
    {
        let data = match read_limited_element_data(reader, element, MAX_INFO_SIZE, "Segment Info") {
            Ok(data) => data,
            Err(error) => {
                reason = Some(format!("Segment Info 无法读取：{error}"));
                continue;
            }
        };
        let (children, unknown) = scan_slice_elements(&data)?;
        if unknown.is_some() {
            reason = Some("Segment Info 包含未知尺寸元素".into());
        }
        for child in children {
            if child.id == ID_TITLE && title.is_empty() {
                title = decode_string(&data[child.data_start as usize..child.end as usize]);
            }
        }
    }
    Ok((title, reason))
}

struct PreferredTrack {
    uid: Option<u64>,
    name: String,
}

fn read_first_media_track<R: Read + Seek>(
    reader: &mut R,
    elements: &[Element],
) -> Result<(PreferredTrack, Option<String>)> {
    let mut reason = None;
    for element in elements
        .iter()
        .copied()
        .filter(|element| element.id == ID_TRACKS)
    {
        let data = match read_limited_element_data(reader, element, MAX_TRACKS_SIZE, "Tracks") {
            Ok(data) => data,
            Err(error) => {
                reason = Some(format!("Tracks 无法读取：{error}"));
                continue;
            }
        };
        let (children, unknown) = scan_slice_elements(&data)?;
        if unknown.is_some() {
            reason = Some("Tracks 包含未知尺寸元素".into());
        }
        for child in children {
            if child.id != ID_TRACK_ENTRY {
                continue;
            }
            let entry = &data[child.data_start as usize..child.end as usize];
            let (fields, _) = scan_slice_elements(entry)?;
            let mut uid = None;
            let mut track_type = None;
            let mut track_name = String::new();
            for field in fields {
                let value = &entry[field.data_start as usize..field.end as usize];
                match field.id {
                    ID_TRACK_UID => uid = decode_uint(value).ok(),
                    ID_TRACK_TYPE => track_type = decode_uint(value).ok(),
                    ID_TRACK_NAME => track_name = decode_string(value),
                    _ => {}
                }
            }
            if matches!(track_type, Some(1 | 2)) {
                return Ok((
                    PreferredTrack {
                        uid,
                        name: track_name,
                    },
                    reason,
                ));
            }
        }
    }
    Ok((
        PreferredTrack {
            uid: None,
            name: String::new(),
        },
        reason,
    ))
}

fn read_tags<R: Read + Seek>(
    reader: &mut R,
    elements: &[Element],
) -> Result<(TagsBundle, Option<String>)> {
    let mut bundle = TagsBundle::default();
    let mut reason = None;
    for element in elements
        .iter()
        .copied()
        .filter(|element| element.id == ID_TAGS)
    {
        let data = match read_limited_element_data(reader, element, MAX_TAGS_SIZE, "Tags") {
            Ok(data) => data,
            Err(error) => {
                reason = Some(format!("Tags 无法读取：{error}"));
                continue;
            }
        };
        match parse_tags_element(&data) {
            Ok((entries, container_crc, unsafe_crc)) => {
                bundle.entries.extend(entries);
                bundle.has_crc |= container_crc;
                if unsafe_crc {
                    reason = Some("Tag 或 SimpleTag 内包含 CRC-32".into());
                }
            }
            Err(error) => reason = Some(format!("Tags 结构无法解析：{error}")),
        }
    }
    Ok((bundle, reason))
}

fn build_fields(selected: Option<&TagRecord>, title_fallback: &str) -> FieldSet {
    let mut fields = FieldSet::document_standard();
    fields.disable(FieldSlot::Modified, "文件修改时间");
    for spec in TAG_SPECS {
        fields.set_label(spec.slot, spec.label);
        let tag_value = selected.and_then(|tag| tag.find_value(spec.aliases));
        let value = if spec.slot == FieldSlot::Title && tag_value.is_none() {
            title_fallback.to_string()
        } else {
            tag_value.unwrap_or_default()
        };
        fields.set_value(spec.slot, value);
    }
    fields
}

fn make_updates(fields: &FieldSet, title_fallback: &str) -> Vec<FieldUpdate> {
    TAG_SPECS
        .iter()
        .map(|spec| {
            let value = fields.value(spec.slot).trim().to_string();
            FieldUpdate {
                value,
                keep_empty: spec.slot == FieldSlot::Title && !title_fallback.is_empty(),
            }
        })
        .collect()
}

fn inspect(path: &Path) -> Result<Inspection> {
    let mut reader = File::open(path)?;
    let file_len = reader.metadata()?.len();
    if file_len < 4 {
        bail!("文件过小，不是有效的 Matroska 文件");
    }
    let ebml_header = read_doctype(&mut reader, file_len)?;
    let (top_level, scan_reason) = scan_elements(&mut reader, ebml_header.end, file_len)?;
    let segments: Vec<Element> = top_level
        .iter()
        .copied()
        .filter(|element| element.id == ID_SEGMENT)
        .collect();
    if segments.is_empty() {
        bail!("没有找到 Matroska Segment");
    }
    let segment = segments[0];
    let mut reasons = Vec::new();
    if let Some(reason) = scan_reason {
        reasons.push(reason);
    }
    if segments.len() > 1 {
        reasons.push("包含多个 Segment".into());
    }
    if segment.size.is_none() {
        reasons.push("Segment 使用未知尺寸".into());
    }
    if segment.end != file_len {
        reasons.push("Segment 后存在额外数据".into());
    }

    let (segment_children, segment_scan_reason) =
        scan_elements(&mut reader, segment.data_start, segment.end)?;
    if let Some(reason) = segment_scan_reason {
        reasons.push(reason);
    }
    if segment_children
        .iter()
        .any(|element| element.id == ID_CRC32)
    {
        reasons.push("Segment 包含 CRC-32".into());
    }

    let (info_title, info_reason) = read_info_title(&mut reader, &segment_children)?;
    if let Some(reason) = info_reason {
        reasons.push(reason);
    }
    let (preferred_track, track_reason) = read_first_media_track(&mut reader, &segment_children)?;
    if let Some(reason) = track_reason {
        reasons.push(reason);
    }
    let (tags, tags_reason) = read_tags(&mut reader, &segment_children)?;
    if let Some(reason) = tags_reason {
        reasons.push(reason);
    }

    let tags_elements: Vec<Element> = segment_children
        .iter()
        .copied()
        .filter(|element| element.id == ID_TAGS)
        .collect();
    let mut seek_patches = Vec::new();
    let mut seek_crcs = Vec::new();
    for element in segment_children
        .iter()
        .copied()
        .filter(|element| element.id == ID_SEEK_HEAD)
    {
        match read_limited_element_data(&mut reader, element, MAX_SEEK_HEAD_SIZE, "SeekHead") {
            Ok(data) => match parse_seek_head(&data) {
                Ok((patches, crc_region, reason)) => {
                    for patch in patches {
                        seek_patches.push(SeekPatch {
                            offset: element.data_start + patch.offset,
                            width: patch.width,
                        });
                    }
                    if let Some(region) = crc_region {
                        seek_crcs.push(SeekCrcPatch {
                            crc_offset: element.data_start + region.crc_offset,
                            range_offset: element.data_start + region.range_offset,
                            range_len: region.range_len,
                        });
                    }
                    if let Some(reason) = reason {
                        reasons.push(reason);
                    }
                }
                Err(error) => reasons.push(format!("SeekHead 结构无法解析：{error}")),
            },
            Err(error) => reasons.push(format!("SeekHead 无法读取：{error}")),
        }
    }

    if segment.size.is_some() && segment.end == file_len {
        let relative_new_position = segment.end.saturating_sub(segment.data_start);
        for patch in &seek_patches {
            if relative_new_position > max_uint_width(patch.width) {
                reasons.push("SeekHead 偏移字段宽度不足以容纳追加后的 Tags".into());
                break;
            }
        }
    }

    let selected_tag = tags.selected_tag(preferred_track.uid);
    let selected_record = selected_tag.and_then(|index| tags.tag(index));
    let using_track_tags = selected_record.is_some_and(|tag| !tag.is_global());
    let title_fallback = if using_track_tags && !preferred_track.name.is_empty() {
        preferred_track.name.clone()
    } else if !info_title.is_empty() {
        info_title.clone()
    } else {
        preferred_track.name.clone()
    };
    let fields = build_fields(selected_record, &title_fallback);
    let read_only_reason = (!reasons.is_empty()).then(|| {
        format!(
            "Matroska 结构无法安全重写（{}）；内嵌标签已设为只读，文件系统属性仍可修改。",
            reasons.join("；")
        )
    });

    Ok(Inspection {
        fields,
        title_fallback,
        tags,
        selected_tag,
        layout: Layout {
            file_len,
            segment,
            tags: tags_elements,
            seek_patches,
            seek_crcs,
        },
        read_only_reason,
    })
}

fn write_tags(path: &Path, inspection: &Inspection, tags_bytes: &[u8]) -> Result<()> {
    let segment = inspection.layout.segment;
    let new_segment_size = segment
        .data_len()
        .checked_add(tags_bytes.len() as u64)
        .ok_or_else(|| anyhow!("Segment 尺寸溢出"))?;
    let encoded_segment_size = encode_vint_width(new_segment_size, segment.size_len)?;
    let new_tags_offset = inspection.layout.file_len;
    let relative_position = new_tags_offset
        .checked_sub(segment.data_start)
        .ok_or_else(|| anyhow!("Tags 位置计算失败"))?;

    let mut encoded_seek_positions = Vec::new();
    for patch in &inspection.layout.seek_patches {
        if relative_position > max_uint_width(patch.width) {
            bail!("SeekHead 偏移字段宽度不足以容纳新 Tags 位置");
        }
        let bytes = relative_position.to_be_bytes();
        encoded_seek_positions.push(bytes[bytes.len() - patch.width as usize..].to_vec());
    }

    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .context("无法打开 Matroska 临时文件")?;

    for element in &inspection.layout.tags {
        if element.size.is_none() {
            bail!("无法替换未知尺寸的 Tags");
        }
        let void = encode_void(element.total_len())?;
        file.seek(SeekFrom::Start(element.start))?;
        file.write_all(&void)?;
    }

    for (patch, bytes) in inspection
        .layout
        .seek_patches
        .iter()
        .zip(encoded_seek_positions)
    {
        file.seek(SeekFrom::Start(patch.offset))?;
        file.write_all(&bytes)?;
    }

    for crc in &inspection.layout.seek_crcs {
        let data = read_region(&mut file, crc.range_offset, crc.range_len)?;
        let checksum = crc32fast::hash(&data).to_be_bytes();
        file.seek(SeekFrom::Start(crc.crc_offset))?;
        file.write_all(&checksum)?;
    }

    file.seek(SeekFrom::Start(segment.size_offset()))?;
    file.write_all(&encoded_segment_size)?;
    file.seek(SeekFrom::Start(inspection.layout.file_len))?;
    file.write_all(tags_bytes)?;
    file.set_len(inspection.layout.file_len + tags_bytes.len() as u64)?;
    file.sync_all()?;
    Ok(())
}

pub fn read(path: &Path, _format: FormatKind) -> Result<FormatReadResult> {
    match inspect(path) {
        Ok(inspection) => Ok(FormatReadResult {
            write_notice: None,
            fields: inspection.fields,
            custom: Vec::new(),
            custom_enabled: false,
            editable: inspection.read_only_reason.is_none(),
            read_only_reason: inspection.read_only_reason,
            warning: None,
        }),
        Err(error) => Ok(FormatReadResult {
            write_notice: None,
            fields: FieldSet::default(),
            custom: Vec::new(),
            custom_enabled: false,
            editable: false,
            read_only_reason: Some(
                "Matroska 结构无法解析；内嵌标签已设为只读，文件系统属性仍可修改。".into(),
            ),
            warning: Some(format!("Matroska 读取失败：{error:#}")),
        }),
    }
}

pub fn save(work_path: &Path, _output_path: &Path, fields: &FieldSet) -> Result<SaveOutput> {
    let mut inspection = inspect(work_path).context("无法解析待保存的 Matroska 文件")?;
    if let Some(reason) = &inspection.read_only_reason {
        bail!("{reason}");
    }

    let selected = match inspection.selected_tag {
        Some(index) => index,
        None => {
            inspection
                .tags
                .entries
                .push(TagsEntry::Tag(TagRecord::new_global()?));
            inspection.tags.tag_count() - 1
        }
    };
    let updates = make_updates(fields, &inspection.title_fallback);
    let tags_bytes = inspection.tags.serialize(selected, &updates)?;
    write_tags(work_path, &inspection, &tags_bytes)?;
    Ok(SaveOutput::ModifiedCopy)
}
