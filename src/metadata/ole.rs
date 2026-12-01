use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use encoding_rs::WINDOWS_1252;

use super::atomic::SaveOutput;
use super::model::{FieldSet, FieldSlot, FormatKind, FormatReadResult};
use super::util::{
    display_to_system_time, filetime_to_system_time, format_short_datetime, system_time_to_filetime,
};

const SUMMARY_STREAM: &str = "\u{5}SummaryInformation";
const DOC_SUMMARY_STREAM: &str = "\u{5}DocumentSummaryInformation";

const SUMMARY_FMTID: [u8; 16] = [
    0xE0, 0x85, 0x9F, 0xF2, 0xF9, 0x4F, 0x68, 0x10, 0xAB, 0x91, 0x08, 0x00, 0x2B, 0x27, 0xB3, 0xD9,
];
const DOC_SUMMARY_FMTID: [u8; 16] = [
    0x02, 0xD5, 0xCD, 0xD5, 0x9C, 0x2E, 0x9B, 0x10, 0x93, 0x97, 0x08, 0x00, 0x2B, 0x2C, 0xF9, 0xAE,
];
const CUSTOM_FMTID: [u8; 16] = [
    0x05, 0xD5, 0xCD, 0xD5, 0x9C, 0x2E, 0x9B, 0x10, 0x93, 0x97, 0x08, 0x00, 0x2B, 0x2C, 0xF9, 0xAE,
];

const VT_I2: u32 = 2;
const VT_I4: u32 = 3;
const VT_R8: u32 = 5;
const VT_BSTR: u32 = 8;
const VT_BOOL: u32 = 11;
const VT_UI2: u32 = 18;
const VT_UI4: u32 = 19;
const VT_I8: u32 = 20;
const VT_UI8: u32 = 21;
const VT_LPSTR: u32 = 30;
const VT_LPWSTR: u32 = 31;
const VT_FILETIME: u32 = 64;

#[derive(Clone, Debug)]
struct PropertySection {
    fmtid: [u8; 16],
    properties: BTreeMap<u32, Vec<u8>>,
}

#[derive(Clone, Debug)]
struct PropertySet {
    system_id: u32,
    clsid: [u8; 16],
    sections: Vec<PropertySection>,
}

fn read_u16(data: &[u8], offset: usize) -> Result<u16> {
    let bytes = data
        .get(offset..offset + 2)
        .ok_or_else(|| anyhow!("属性流数据截断"))?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Result<u32> {
    let bytes = data
        .get(offset..offset + 4)
        .ok_or_else(|| anyhow!("属性流数据截断"))?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn push_u16(output: &mut Vec<u8>, value: u16) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(output: &mut Vec<u8>, value: u32) {
    output.extend_from_slice(&value.to_le_bytes());
}

fn parse_property_set(data: &[u8]) -> Result<PropertySet> {
    if read_u16(data, 0)? != 0xFFFE {
        bail!("属性流字节序标记无效");
    }
    let system_id = read_u32(data, 4)?;
    let clsid: [u8; 16] = data
        .get(8..24)
        .ok_or_else(|| anyhow!("属性流 CLSID 截断"))?
        .try_into()
        .unwrap();
    let section_count = read_u32(data, 24)? as usize;
    if section_count == 0 || section_count > 16 {
        bail!("属性流节数量异常");
    }

    let mut sections = Vec::with_capacity(section_count);
    for index in 0..section_count {
        let header_offset = 28 + index * 20;
        let fmtid: [u8; 16] = data
            .get(header_offset..header_offset + 16)
            .ok_or_else(|| anyhow!("属性流节头截断"))?
            .try_into()
            .unwrap();
        let section_offset = read_u32(data, header_offset + 16)? as usize;
        if section_offset + 8 > data.len() {
            bail!("属性流节偏移超出范围");
        }
        let byte_count = read_u32(data, section_offset)? as usize;
        let property_count = read_u32(data, section_offset + 4)? as usize;
        let section_end = section_offset
            .checked_add(byte_count)
            .filter(|end| *end <= data.len())
            .ok_or_else(|| anyhow!("属性流节长度无效"))?;
        if 8 + property_count.saturating_mul(8) > byte_count {
            bail!("属性流属性数量无效");
        }

        let mut entries = Vec::with_capacity(property_count);
        for property_index in 0..property_count {
            let offset = section_offset + 8 + property_index * 8;
            let id = read_u32(data, offset)?;
            let value_offset = read_u32(data, offset + 4)? as usize;
            let absolute = section_offset
                .checked_add(value_offset)
                .filter(|position| *position + 4 <= section_end)
                .ok_or_else(|| anyhow!("属性值偏移无效"))?;
            entries.push((id, absolute));
        }
        entries.sort_by_key(|(_, offset)| *offset);

        let mut properties = BTreeMap::new();
        for (entry_index, (id, offset)) in entries.iter().enumerate() {
            let end = entries
                .get(entry_index + 1)
                .map(|(_, next)| *next)
                .unwrap_or(section_end);
            if end < *offset {
                bail!("属性值区间无效");
            }
            properties.insert(*id, data[*offset..end].to_vec());
        }
        sections.push(PropertySection { fmtid, properties });
    }

    Ok(PropertySet {
        system_id,
        clsid,
        sections,
    })
}

fn serialize_property_set(property_set: &PropertySet) -> Result<Vec<u8>> {
    let section_count = property_set.sections.len();
    if section_count == 0 || section_count > 16 {
        bail!("属性流没有有效节");
    }
    let mut section_blobs = Vec::with_capacity(section_count);
    for section in &property_set.sections {
        let mut blob = Vec::new();
        let property_count = section.properties.len() as u32;
        let header_size = 8 + section.properties.len() * 8;
        push_u32(&mut blob, 0);
        push_u32(&mut blob, property_count);
        let mut value_offset = header_size;
        let mut value_blob = Vec::new();
        for (id, value) in &section.properties {
            push_u32(&mut blob, *id);
            push_u32(&mut blob, value_offset as u32);
            value_blob.extend_from_slice(value);
            let padding = (4 - (value.len() % 4)) % 4;
            value_blob.extend(std::iter::repeat_n(0u8, padding));
            value_offset += value.len() + padding;
        }
        blob.extend_from_slice(&value_blob);
        let byte_count = blob.len() as u32;
        blob[0..4].copy_from_slice(&byte_count.to_le_bytes());
        section_blobs.push(blob);
    }

    let header_size = 28 + section_count * 20;
    let mut output = Vec::new();
    push_u16(&mut output, 0xFFFE);
    push_u16(&mut output, 0);
    push_u32(&mut output, property_set.system_id);
    output.extend_from_slice(&property_set.clsid);
    push_u32(&mut output, section_count as u32);

    let mut current_offset = header_size;
    for (section, blob) in property_set.sections.iter().zip(section_blobs.iter()) {
        output.extend_from_slice(&section.fmtid);
        push_u32(&mut output, current_offset as u32);
        current_offset += blob.len();
    }
    for blob in section_blobs {
        output.extend_from_slice(&blob);
    }
    Ok(output)
}

fn section_codepage(section: &PropertySection) -> u16 {
    section
        .properties
        .get(&1)
        .and_then(|raw| {
            if raw.len() >= 6 && read_u32(raw, 0).ok() == Some(VT_I2) {
                read_u16(raw, 4).ok()
            } else if raw.len() >= 8 && read_u32(raw, 0).ok() == Some(VT_I4) {
                read_u32(raw, 4).ok().map(|value| value as u16)
            } else {
                None
            }
        })
        .unwrap_or(1252)
}

fn decode_lpstr(raw: &[u8], codepage: u16) -> String {
    if raw.len() < 4 {
        return String::new();
    }
    let bytes = &raw[4..];
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    match codepage {
        65001 => String::from_utf8_lossy(&bytes[..end]).to_string(),
        1200 => {
            let end = end - (end % 2);
            String::from_utf16_lossy(
                &bytes[..end]
                    .chunks_exact(2)
                    .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
                    .collect::<Vec<_>>(),
            )
        }
        _ => WINDOWS_1252
            .decode_without_bom_handling(&bytes[..end])
            .0
            .to_string(),
    }
}

fn decode_lpwstr(raw: &[u8]) -> String {
    if raw.len() < 4 {
        return String::new();
    }
    let bytes = &raw[4..];
    let units = bytes
        .chunks_exact(2)
        .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
        .take_while(|unit| *unit != 0)
        .collect::<Vec<_>>();
    String::from_utf16_lossy(&units)
}

fn property_value(raw: Option<&Vec<u8>>, codepage: u16) -> String {
    let Some(raw) = raw else {
        return String::new();
    };
    let Ok(value_type) = read_u32(raw, 0) else {
        return String::new();
    };
    match value_type {
        VT_LPSTR => decode_lpstr(raw, codepage),
        VT_LPWSTR => decode_lpwstr(raw),
        VT_BSTR => {
            if raw.len() <= 4 {
                return String::new();
            }
            let bytes = &raw[4..];
            let units = bytes
                .chunks_exact(2)
                .map(|chunk| u16::from_le_bytes([chunk[0], chunk[1]]))
                .take_while(|unit| *unit != 0)
                .collect::<Vec<_>>();
            String::from_utf16_lossy(&units)
        }
        VT_I2 if raw.len() >= 6 => i16::from_le_bytes([raw[4], raw[5]]).to_string(),
        VT_UI2 if raw.len() >= 6 => u16::from_le_bytes([raw[4], raw[5]]).to_string(),
        VT_I4 if raw.len() >= 8 => i32::from_le_bytes(raw[4..8].try_into().unwrap()).to_string(),
        VT_UI4 if raw.len() >= 8 => u32::from_le_bytes(raw[4..8].try_into().unwrap()).to_string(),
        VT_I8 if raw.len() >= 12 => i64::from_le_bytes(raw[4..12].try_into().unwrap()).to_string(),
        VT_UI8 if raw.len() >= 12 => u64::from_le_bytes(raw[4..12].try_into().unwrap()).to_string(),
        VT_BOOL if raw.len() >= 8 => {
            if u32::from_le_bytes(raw[4..8].try_into().unwrap()) != 0 {
                "是".into()
            } else {
                "否".into()
            }
        }
        VT_FILETIME if raw.len() >= 12 => {
            let filetime = u64::from_le_bytes(raw[4..12].try_into().unwrap());
            filetime_to_system_time(filetime)
                .map(format_short_datetime)
                .unwrap_or_default()
        }
        VT_R8 if raw.len() >= 12 => f64::from_le_bytes(raw[4..12].try_into().unwrap()).to_string(),
        _ => String::new(),
    }
}

fn string_property(value: &str) -> Option<Vec<u8>> {
    if value.trim().is_empty() {
        return None;
    }
    let mut raw = Vec::new();
    push_u32(&mut raw, VT_LPWSTR);
    for unit in value.encode_utf16() {
        raw.extend_from_slice(&unit.to_le_bytes());
    }
    raw.extend_from_slice(&0u16.to_le_bytes());
    Some(raw)
}

fn filetime_property(value: &str, label: &str) -> Result<Option<Vec<u8>>> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    let system_time = display_to_system_time(value)
        .ok_or_else(|| anyhow!("{label}格式无效，请使用 YYYY-MM-DD HH:MM"))?;
    let mut raw = Vec::new();
    push_u32(&mut raw, VT_FILETIME);
    raw.extend_from_slice(&system_time_to_filetime(system_time).to_le_bytes());
    Ok(Some(raw))
}

fn read_named_stream(
    compound: &mut cfb::CompoundFile<std::fs::File>,
    name: &str,
) -> Result<Option<Vec<u8>>> {
    let mut stream = match compound.open_stream(name) {
        Ok(stream) => stream,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("无法打开 OLE 流 {name:?}")),
    };
    let mut data = Vec::new();
    stream
        .read_to_end(&mut data)
        .with_context(|| format!("无法读取 OLE 流 {name:?}"))?;
    Ok(Some(data))
}

fn stream_exists(compound: &mut cfb::CompoundFile<std::fs::File>, name: &str) -> bool {
    compound.open_stream(name).is_ok()
}

fn find_section<'a>(set: &'a PropertySet, fmtid: &[u8; 16]) -> Option<&'a PropertySection> {
    set.sections.iter().find(|section| &section.fmtid == fmtid)
}

fn read_summary(section: &PropertySection, fields: &mut FieldSet) {
    let codepage = section_codepage(section);
    fields.set_value(
        FieldSlot::Title,
        property_value(section.properties.get(&2), codepage),
    );
    fields.set_value(
        FieldSlot::Subject,
        property_value(section.properties.get(&3), codepage),
    );
    fields.set_value(
        FieldSlot::Author,
        property_value(section.properties.get(&4), codepage),
    );
    fields.set_value(
        FieldSlot::Keywords,
        property_value(section.properties.get(&5), codepage),
    );
    fields.set_value(
        FieldSlot::Comments,
        property_value(section.properties.get(&6), codepage),
    );
    fields.set_value(
        FieldSlot::Actor,
        property_value(section.properties.get(&8), codepage),
    );
    fields.set_value(
        FieldSlot::Version,
        property_value(section.properties.get(&9), codepage),
    );
    fields.set_value(
        FieldSlot::Created,
        property_value(section.properties.get(&12), codepage),
    );
    fields.set_value(
        FieldSlot::Modified,
        property_value(section.properties.get(&13), codepage),
    );
}

fn read_doc_summary(section: &PropertySection, fields: &mut FieldSet) {
    let codepage = section_codepage(section);
    fields.set_value(
        FieldSlot::Category,
        property_value(section.properties.get(&2), codepage),
    );
    fields.set_value(
        FieldSlot::Extended2,
        property_value(section.properties.get(&14), codepage),
    );
    fields.set_value(
        FieldSlot::Extended1,
        property_value(section.properties.get(&15), codepage),
    );
    fields.set_value(
        FieldSlot::Link,
        property_value(section.properties.get(&22), codepage),
    );
    fields.set_value(
        FieldSlot::Status,
        property_value(section.properties.get(&26), codepage),
    );
    fields.set_value(
        FieldSlot::Language,
        property_value(section.properties.get(&27), codepage),
    );
    fields.set_value(
        FieldSlot::Extended3,
        property_value(section.properties.get(&28), codepage),
    );
    fields.set_label(FieldSlot::Extended3, "文档版本");
}

pub fn read(path: &Path, _format: FormatKind) -> Result<FormatReadResult> {
    let mut compound = match cfb::open(path) {
        Ok(compound) => compound,
        Err(error) => {
            return Ok(FormatReadResult {
                write_notice: None,
                fields: FieldSet::default(),
                custom: Vec::new(),
                custom_enabled: false,
                editable: false,
                read_only_reason: Some("旧版 Office 复合文档结构无法解析。".into()),
                warning: Some(format!("OLE 读取失败：{error}")),
            });
        }
    };

    if stream_exists(&mut compound, "EncryptionInfo")
        || stream_exists(&mut compound, "EncryptedPackage")
    {
        let mut fields = FieldSet::document_standard();
        for slot in FieldSlot::ALL {
            fields.disable(slot, slot.default_label());
        }
        return Ok(FormatReadResult {
            write_notice: None,
            fields,
            custom: Vec::new(),
            custom_enabled: false,
            editable: false,
            read_only_reason: Some(
                "检测到 Office 加密容器，当前版本仅读取文件系统属性，不执行写回。".into(),
            ),
            warning: None,
        });
    }

    let summary_bytes = read_named_stream(&mut compound, SUMMARY_STREAM)?;
    let doc_summary_bytes = read_named_stream(&mut compound, DOC_SUMMARY_STREAM)?;
    let mut fields = FieldSet::document_standard();
    let mut warnings = Vec::new();
    let mut has_summary = false;

    if let Some(bytes) = summary_bytes {
        let property_set = parse_property_set(&bytes).context("解析旧版 Office 摘要属性失败")?;
        if let Some(section) = find_section(&property_set, &SUMMARY_FMTID) {
            read_summary(section, &mut fields);
            has_summary = true;
        } else {
            warnings.push("摘要属性流中未找到标准属性节。".to_string());
        }
    } else {
        warnings.push("缺少 SummaryInformation 属性流。".to_string());
    }

    if let Some(bytes) = doc_summary_bytes {
        match parse_property_set(&bytes) {
            Ok(property_set) => {
                if let Some(section) = find_section(&property_set, &DOC_SUMMARY_FMTID) {
                    read_doc_summary(section, &mut fields);
                }
                if find_section(&property_set, &CUSTOM_FMTID).is_some() {
                    warnings.push("旧版 Office 自定义属性当前以只读方式跳过。".to_string());
                }
            }
            Err(error) => warnings.push(format!("文档摘要属性解析失败：{error}")),
        }
    } else {
        for slot in [
            FieldSlot::Category,
            FieldSlot::Extended1,
            FieldSlot::Extended2,
            FieldSlot::Status,
            FieldSlot::Language,
            FieldSlot::Extended3,
            FieldSlot::Link,
        ] {
            fields.disable(slot, slot.default_label());
        }
    }

    let editable = has_summary;
    Ok(FormatReadResult {
        write_notice: None,
        fields,
        custom: Vec::new(),
        custom_enabled: false,
        editable,
        read_only_reason: (!editable).then(|| {
            "该旧版 Office 文件缺少可安全修改的摘要属性流，当前仅显示文件系统属性。".into()
        }),
        warning: (!warnings.is_empty()).then(|| warnings.join("  ")),
    })
}

fn apply_string(section: &mut PropertySection, id: u32, value: &str) {
    match string_property(value) {
        Some(raw) => {
            section.properties.insert(id, raw);
        }
        None => {
            section.properties.remove(&id);
        }
    }
}

fn update_summary(section: &mut PropertySection, fields: &FieldSet) -> Result<()> {
    apply_string(section, 2, fields.value(FieldSlot::Title));
    apply_string(section, 3, fields.value(FieldSlot::Subject));
    apply_string(section, 4, fields.value(FieldSlot::Author));
    apply_string(section, 5, fields.value(FieldSlot::Keywords));
    apply_string(section, 6, fields.value(FieldSlot::Comments));
    apply_string(section, 8, fields.value(FieldSlot::Actor));
    apply_string(section, 9, fields.value(FieldSlot::Version));
    match filetime_property(fields.value(FieldSlot::Created), "创建时间")? {
        Some(raw) => {
            section.properties.insert(12, raw);
        }
        None => {
            section.properties.remove(&12);
        }
    }
    match filetime_property(fields.value(FieldSlot::Modified), "修改时间")? {
        Some(raw) => {
            section.properties.insert(13, raw);
        }
        None => {
            section.properties.remove(&13);
        }
    }
    Ok(())
}

fn update_doc_summary(section: &mut PropertySection, fields: &FieldSet) {
    apply_string(section, 2, fields.value(FieldSlot::Category));
    apply_string(section, 14, fields.value(FieldSlot::Extended2));
    apply_string(section, 15, fields.value(FieldSlot::Extended1));
    apply_string(section, 22, fields.value(FieldSlot::Link));
    apply_string(section, 26, fields.value(FieldSlot::Status));
    apply_string(section, 27, fields.value(FieldSlot::Language));
    apply_string(section, 28, fields.value(FieldSlot::Extended3));
}

fn write_named_stream(
    compound: &mut cfb::CompoundFile<std::fs::File>,
    name: &str,
    data: &[u8],
) -> Result<()> {
    let mut stream = compound
        .open_stream(name)
        .with_context(|| format!("无法打开 OLE 流 {name:?}"))?;
    stream.set_len(0).context("无法缩短属性流")?;
    stream.seek(SeekFrom::Start(0)).context("无法定位属性流")?;
    stream.write_all(data).context("无法写入属性流")?;
    stream.flush().context("无法刷新属性流")?;
    Ok(())
}

pub fn save(work_path: &Path, _output_path: &Path, fields: &FieldSet) -> Result<SaveOutput> {
    let mut compound = cfb::open_rw(work_path).context("无法以写模式打开旧版 Office 文件")?;
    if stream_exists(&mut compound, "EncryptionInfo")
        || stream_exists(&mut compound, "EncryptedPackage")
    {
        bail!("Office 文件已加密，已取消保存");
    }

    let summary_bytes = read_named_stream(&mut compound, SUMMARY_STREAM)?
        .ok_or_else(|| anyhow!("缺少 SummaryInformation 属性流"))?;
    let mut summary_set = parse_property_set(&summary_bytes).context("解析摘要属性失败")?;
    let summary_section = summary_set
        .sections
        .iter_mut()
        .find(|section| section.fmtid == SUMMARY_FMTID)
        .ok_or_else(|| anyhow!("摘要属性流中没有标准属性节"))?;
    update_summary(summary_section, fields)?;
    let serialized = serialize_property_set(&summary_set)?;
    write_named_stream(&mut compound, SUMMARY_STREAM, &serialized)?;

    if let Some(doc_summary_bytes) = read_named_stream(&mut compound, DOC_SUMMARY_STREAM)? {
        let mut doc_summary_set =
            parse_property_set(&doc_summary_bytes).context("解析文档摘要属性失败")?;
        if let Some(section) = doc_summary_set
            .sections
            .iter_mut()
            .find(|section| section.fmtid == DOC_SUMMARY_FMTID)
        {
            update_doc_summary(section, fields);
            let serialized = serialize_property_set(&doc_summary_set)?;
            write_named_stream(&mut compound, DOC_SUMMARY_STREAM, &serialized)?;
        }
    }

    Ok(SaveOutput::ModifiedCopy)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::{FieldSlot, FileAttributes, load_document, save_document};

    fn codepage_property() -> Vec<u8> {
        let mut raw = Vec::new();
        push_u32(&mut raw, VT_I2);
        push_u16(&mut raw, 1252);
        raw.extend_from_slice(&[0, 0]);
        raw
    }

    #[test]
    fn property_set_round_trip_and_cfb_save() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("sample.doc");
        {
            let mut compound = cfb::create(&path).unwrap();
            let mut summary = PropertySection {
                fmtid: SUMMARY_FMTID,
                properties: BTreeMap::new(),
            };
            summary.properties.insert(1, codepage_property());
            summary
                .properties
                .insert(2, string_property("Legacy title").unwrap());
            summary
                .properties
                .insert(4, string_property("Legacy author").unwrap());
            let summary_set = PropertySet {
                system_id: 0,
                clsid: [0; 16],
                sections: vec![summary],
            };
            let mut stream = compound.create_stream(SUMMARY_STREAM).unwrap();
            stream
                .write_all(&serialize_property_set(&summary_set).unwrap())
                .unwrap();

            let mut doc_summary = PropertySection {
                fmtid: DOC_SUMMARY_FMTID,
                properties: BTreeMap::new(),
            };
            doc_summary.properties.insert(1, codepage_property());
            doc_summary
                .properties
                .insert(15, string_property("Legacy Company").unwrap());
            let doc_summary_set = PropertySet {
                system_id: 0,
                clsid: [0; 16],
                sections: vec![doc_summary],
            };
            let mut stream = compound.create_stream(DOC_SUMMARY_STREAM).unwrap();
            stream
                .write_all(&serialize_property_set(&doc_summary_set).unwrap())
                .unwrap();
            let mut word = compound.create_stream("WordDocument").unwrap();
            word.write_all(b"not-a-real-word-stream").unwrap();
        }

        let mut document = load_document(&path).unwrap();
        assert!(document.metadata_editable);
        assert_eq!(document.fields.value(FieldSlot::Title), "Legacy title");
        assert_eq!(
            document.fields.value(FieldSlot::Extended1),
            "Legacy Company"
        );

        document
            .fields
            .set_value(FieldSlot::Title, "Updated Legacy");
        document
            .fields
            .set_value(FieldSlot::Extended1, "Updated Company");
        save_document(
            &document,
            &document.fields,
            &document.custom,
            FileAttributes::default(),
            &path,
            true,
        )
        .unwrap();

        let reloaded = load_document(&path).unwrap();
        assert_eq!(reloaded.fields.value(FieldSlot::Title), "Updated Legacy");
        assert_eq!(
            reloaded.fields.value(FieldSlot::Extended1),
            "Updated Company"
        );
    }
}
