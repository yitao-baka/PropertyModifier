use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use chrono::{Datelike, Local, TimeZone, Timelike};
use lopdf::{Dictionary, Document, Object, decode_text_string, text_string};
use roxmltree::Node;

use super::atomic::SaveOutput;
use super::model::{FieldSet, FieldSlot, FormatKind, FormatReadResult};
use super::util::{local_datetime_to_rfc3339, parse_datetime_display, rfc3339_to_display};
use super::xml;

const RDF_NS: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const XMP_NS: &str = "http://ns.adobe.com/xap/1.0/";
const PDF_NS: &str = "http://ns.adobe.com/pdf/1.3/";

fn dictionary_string(dictionary: &Dictionary, key: &[u8]) -> String {
    dictionary
        .get(key)
        .ok()
        .and_then(|object| decode_text_string(object).ok())
        .unwrap_or_default()
}

fn pdf_date_to_display(value: &str) -> String {
    let value = value.trim();
    let Some(body) = value.strip_prefix("D:") else {
        return value.to_string();
    };
    let digits = body
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect::<String>();
    if digits.len() < 4 {
        return value.to_string();
    }
    let year = &digits[0..4];
    let month = if digits.len() >= 6 {
        &digits[4..6]
    } else {
        "01"
    };
    let day = if digits.len() >= 8 {
        &digits[6..8]
    } else {
        "01"
    };
    let hour = if digits.len() >= 10 {
        &digits[8..10]
    } else {
        "00"
    };
    let minute = if digits.len() >= 12 {
        &digits[10..12]
    } else {
        "00"
    };
    format!("{year}-{month}-{day} {hour}:{minute}")
}

fn display_to_pdf_date(value: &str, label: &str) -> Result<Option<String>> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    let parsed = parse_datetime_display(value)
        .ok_or_else(|| anyhow!("{label}格式无效，请使用 YYYY-MM-DD HH:MM"))?;
    let local = Local
        .from_local_datetime(&parsed)
        .earliest()
        .ok_or_else(|| anyhow!("{label}不在有效时区范围内"))?;
    let offset = local.offset().local_minus_utc();
    let sign = if offset >= 0 { '+' } else { '-' };
    let absolute = offset.abs();
    Ok(Some(format!(
        "D:{:04}{:02}{:02}{:02}{:02}{:02}{sign}{:02}'{:02}'",
        local.year(),
        local.month(),
        local.day(),
        local.hour(),
        local.minute(),
        local.second(),
        absolute / 3600,
        (absolute % 3600) / 60
    )))
}

fn xmp_rdf_li(xml_text: &str, container_ns: &str, container_name: &str) -> String {
    let Ok(document) = xml::parse(xml_text) else {
        return String::new();
    };
    let Some(container) = document.descendants().find(|node| {
        node.is_element()
            && node.tag_name().namespace() == Some(container_ns)
            && node.tag_name().name() == container_name
    }) else {
        return String::new();
    };
    container
        .descendants()
        .find(|node| {
            node.is_element()
                && node.tag_name().namespace() == Some(RDF_NS)
                && node.tag_name().name() == "li"
        })
        .map(xml::text)
        .unwrap_or_default()
}

fn xmp_simple(xml_text: &str, namespace: &str, local: &str) -> String {
    let Ok(document) = xml::parse(xml_text) else {
        return String::new();
    };
    document
        .descendants()
        .find(|node| {
            node.is_element()
                && node.tag_name().namespace() == Some(namespace)
                && node.tag_name().name() == local
        })
        .map(xml::text)
        .unwrap_or_default()
}

fn metadata_stream_id(document: &Document) -> Option<lopdf::ObjectId> {
    document
        .catalog()
        .ok()
        .and_then(|catalog| catalog.get(b"Metadata").ok())
        .and_then(|object| object.as_reference().ok())
}

fn read_xmp(document: &Document) -> Option<String> {
    let id = metadata_stream_id(document)?;
    let stream = document.get_object(id).ok()?.as_stream().ok()?;
    let content = stream.get_plain_content().ok()?;
    String::from_utf8(content).ok()
}

fn info_dictionary(document: &Document) -> Option<&Dictionary> {
    match document.trailer.get(b"Info").ok()? {
        Object::Reference(id) => document.get_dictionary(*id).ok(),
        Object::Dictionary(dictionary) => Some(dictionary),
        _ => None,
    }
}

fn dictionary_or_stream_is_signature(dictionary: &Dictionary) -> bool {
    dictionary
        .get(b"FT")
        .ok()
        .and_then(|object| object.as_name().ok())
        == Some(b"Sig")
        || dictionary.get(b"ByteRange").is_ok()
}

fn has_signature(document: &Document) -> bool {
    document.objects.values().any(|object| match object {
        Object::Dictionary(dictionary) => dictionary_or_stream_is_signature(dictionary),
        Object::Stream(stream) => dictionary_or_stream_is_signature(&stream.dict),
        _ => false,
    })
}

pub fn read(path: &Path, _format: FormatKind) -> Result<FormatReadResult> {
    let document = match Document::load(path) {
        Ok(document) => document,
        Err(error) => {
            let mut fields = FieldSet::default();
            fields.disable(FieldSlot::Category, "类别");
            return Ok(FormatReadResult {
                write_notice: None,
                fields,
                custom: Vec::new(),
                custom_enabled: false,
                editable: false,
                read_only_reason: Some(
                    "PDF 无法读取，可能已加密、受密码保护或文件结构损坏。当前仅显示文件系统属性。"
                        .into(),
                ),
                warning: Some(format!("PDF 解析失败：{error}")),
            });
        }
    };

    let encrypted = document.trailer.get(b"Encrypt").is_ok();
    let signed = has_signature(&document);
    let mut fields = FieldSet::document_standard();
    fields.disable(FieldSlot::Category, "类别");
    fields.disable(FieldSlot::Comments, "备注");
    fields.disable(FieldSlot::Extended3, "线性化");
    fields.disable(FieldSlot::Link, "文档 ID");
    fields.set_label(FieldSlot::Actor, "生成工具");
    fields.set_label(FieldSlot::Version, "创建工具");

    if let Some(info) = info_dictionary(&document) {
        fields.set_value(FieldSlot::Title, dictionary_string(info, b"Title"));
        fields.set_value(FieldSlot::Subject, dictionary_string(info, b"Subject"));
        fields.set_value(FieldSlot::Author, dictionary_string(info, b"Author"));
        fields.set_value(FieldSlot::Keywords, dictionary_string(info, b"Keywords"));
        fields.set_value(FieldSlot::Actor, dictionary_string(info, b"Producer"));
        fields.set_value(FieldSlot::Version, dictionary_string(info, b"Creator"));
        fields.set_value(
            FieldSlot::Created,
            pdf_date_to_display(&dictionary_string(info, b"CreationDate")),
        );
        fields.set_value(
            FieldSlot::Modified,
            pdf_date_to_display(&dictionary_string(info, b"ModDate")),
        );
    }

    if let Some(xmp) = read_xmp(&document) {
        let title = xmp_rdf_li(&xmp, DC_NS, "title");
        if !title.is_empty() {
            fields.set_value(FieldSlot::Title, title);
        }
        let author = xmp_rdf_li(&xmp, DC_NS, "creator");
        if !author.is_empty() {
            fields.set_value(FieldSlot::Author, author);
        }
        let subject = xmp_rdf_li(&xmp, DC_NS, "subject");
        if !subject.is_empty() {
            fields.set_value(FieldSlot::Subject, subject);
        }
        let keywords = xmp_simple(&xmp, PDF_NS, "Keywords");
        if !keywords.is_empty() {
            fields.set_value(FieldSlot::Keywords, keywords);
        }
        let created = xmp_simple(&xmp, XMP_NS, "CreateDate");
        if !created.is_empty() {
            fields.set_value(FieldSlot::Created, rfc3339_to_display(&created));
        }
        let modified = xmp_simple(&xmp, XMP_NS, "ModifyDate");
        if !modified.is_empty() {
            fields.set_value(FieldSlot::Modified, rfc3339_to_display(&modified));
        }
    }

    let language = document
        .catalog()
        .ok()
        .and_then(|catalog| {
            catalog
                .get(b"Lang")
                .ok()
                .and_then(|object| decode_text_string(object).ok())
        })
        .unwrap_or_default();
    fields.set_value(FieldSlot::Language, language);
    fields.set_label(FieldSlot::Language, "文档语言");

    fields.set_readonly(FieldSlot::Extended1, "PDF 版本", document.version.clone());
    fields.set_readonly(
        FieldSlot::Extended2,
        "页数",
        document.get_pages().len().to_string(),
    );
    fields.set_readonly(
        FieldSlot::Status,
        "加密状态",
        if encrypted { "已加密" } else { "未加密" },
    );
    fields.set_readonly(
        FieldSlot::Extended3,
        "线性化",
        if document.linearization.is_some() {
            "是"
        } else {
            "否"
        },
    );

    let mut warnings = Vec::new();
    if document.xref_recovery.is_some() {
        warnings.push("PDF 交叉引用表已被修复，保存时会重写为标准结构。".to_string());
    }
    if encrypted {
        warnings.push("该 PDF 已加密，属性修改已锁定。".to_string());
    }
    if signed {
        warnings.push("检测到数字签名，修改元数据会使签名失效。".to_string());
    }

    let read_only_reason = if encrypted {
        Some("PDF 已加密或受密码保护，当前版本仅读取属性，不执行写回。".into())
    } else if signed {
        Some("检测到 PDF 数字签名。修改元数据会使签名失效，因此以只读方式打开。".into())
    } else {
        None
    };

    Ok(FormatReadResult {
        write_notice: None,
        fields,
        custom: Vec::new(),
        custom_enabled: false,
        editable: read_only_reason.is_none(),
        read_only_reason,
        warning: (!warnings.is_empty()).then(|| warnings.join("  ")),
    })
}

fn set_info_text(dictionary: &mut Dictionary, key: &[u8], value: &str) {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        dictionary.remove(key);
    } else {
        dictionary.set(key, text_string(trimmed));
    }
}

fn ensure_info_id(document: &mut Document) -> Result<lopdf::ObjectId> {
    if let Ok(Object::Reference(id)) = document.trailer.get(b"Info").cloned() {
        return Ok(id);
    }
    let id = document.add_object(Object::Dictionary(Dictionary::new()));
    document.trailer.set("Info", Object::Reference(id));
    Ok(id)
}

fn update_info(document: &mut Document, fields: &FieldSet) -> Result<()> {
    let info_id = ensure_info_id(document)?;
    let info = document
        .get_dictionary_mut(info_id)
        .context("无法创建 PDF Info 字典")?;
    set_info_text(info, b"Title", fields.value(FieldSlot::Title));
    set_info_text(info, b"Subject", fields.value(FieldSlot::Subject));
    set_info_text(info, b"Author", fields.value(FieldSlot::Author));
    set_info_text(info, b"Keywords", fields.value(FieldSlot::Keywords));
    set_info_text(info, b"Producer", fields.value(FieldSlot::Actor));
    set_info_text(info, b"Creator", fields.value(FieldSlot::Version));
    match display_to_pdf_date(fields.value(FieldSlot::Created), "创建时间")? {
        Some(date) => {
            info.set("CreationDate", text_string(&date));
        }
        None => {
            info.remove(b"CreationDate");
        }
    }
    match display_to_pdf_date(fields.value(FieldSlot::Modified), "修改时间")? {
        Some(date) => {
            info.set("ModDate", text_string(&date));
        }
        None => {
            info.remove(b"ModDate");
        }
    }
    Ok(())
}

fn first_descendant<'a, 'input>(
    root: Node<'a, 'input>,
    namespace: &str,
    local: &str,
) -> Option<Node<'a, 'input>> {
    root.descendants().find(|node| {
        node.is_element()
            && node.tag_name().namespace() == Some(namespace)
            && node.tag_name().name() == local
    })
}

fn xmp_edit_for_container(
    xml_text: &str,
    container_namespace: &str,
    container_local: &str,
    value: &str,
) -> Result<Option<xml::XmlEdit>> {
    let document = xml::parse(xml_text).context("解析 PDF XMP 失败")?;
    let Some(container) = first_descendant(
        document.root_element(),
        container_namespace,
        container_local,
    ) else {
        return Ok(None);
    };
    let Some(leaf) = container.descendants().find(|node| {
        node.is_element()
            && node.tag_name().namespace() == Some(RDF_NS)
            && node.tag_name().name() == "li"
    }) else {
        return Ok(None);
    };
    Ok(Some(xml::replace_leaf_text(xml_text, leaf, value)?))
}

fn xmp_edit_for_simple(
    xml_text: &str,
    namespace: &str,
    local: &str,
    value: &str,
) -> Result<Option<xml::XmlEdit>> {
    let document = xml::parse(xml_text).context("解析 PDF XMP 失败")?;
    let Some(node) = first_descendant(document.root_element(), namespace, local) else {
        return Ok(None);
    };
    Ok(Some(xml::replace_leaf_text(xml_text, node, value)?))
}

fn update_xmp(document: &mut Document, fields: &FieldSet) -> Result<()> {
    let Some(metadata_id) = metadata_stream_id(document) else {
        return Ok(());
    };
    let new_content = {
        let stream = document
            .get_object(metadata_id)
            .and_then(Object::as_stream)
            .context("PDF XMP 元数据流无效")?;
        let content = stream
            .get_plain_content_with_limit(16 * 1024 * 1024)
            .context("无法解压 PDF XMP 元数据")?;
        let text = String::from_utf8(content).context("PDF XMP 不是 UTF-8 文本")?;
        let mut edits = Vec::new();

        if let Some(edit) =
            xmp_edit_for_container(&text, DC_NS, "title", fields.value(FieldSlot::Title))?
        {
            edits.push(edit);
        }
        if let Some(edit) =
            xmp_edit_for_container(&text, DC_NS, "creator", fields.value(FieldSlot::Author))?
        {
            edits.push(edit);
        }
        if let Some(edit) =
            xmp_edit_for_container(&text, DC_NS, "subject", fields.value(FieldSlot::Subject))?
        {
            edits.push(edit);
        }
        if let Some(edit) =
            xmp_edit_for_simple(&text, PDF_NS, "Keywords", fields.value(FieldSlot::Keywords))?
        {
            edits.push(edit);
        }
        if let Some(edit) = xmp_edit_for_simple(
            &text,
            XMP_NS,
            "CreatorTool",
            fields.value(FieldSlot::Version),
        )? {
            edits.push(edit);
        }
        if let Some(edit) =
            xmp_edit_for_simple(&text, PDF_NS, "Producer", fields.value(FieldSlot::Actor))?
        {
            edits.push(edit);
        }
        let created = if fields.value(FieldSlot::Created).trim().is_empty() {
            String::new()
        } else {
            local_datetime_to_rfc3339(fields.value(FieldSlot::Created))
                .ok_or_else(|| anyhow!("创建时间格式无效"))?
        };
        if let Some(edit) = xmp_edit_for_simple(&text, XMP_NS, "CreateDate", &created)? {
            edits.push(edit);
        }
        let modified = if fields.value(FieldSlot::Modified).trim().is_empty() {
            String::new()
        } else {
            local_datetime_to_rfc3339(fields.value(FieldSlot::Modified))
                .ok_or_else(|| anyhow!("修改时间格式无效"))?
        };
        if let Some(edit) = xmp_edit_for_simple(&text, XMP_NS, "ModifyDate", &modified)? {
            edits.push(edit);
        }

        xml::apply_edits(&text, edits)?.into_bytes()
    };

    let stream = document
        .get_object_mut(metadata_id)
        .and_then(Object::as_stream_mut)
        .context("PDF XMP 元数据流无效")?;
    stream.set_plain_content(new_content);
    stream.compress().context("无法压缩更新后的 PDF XMP")?;
    Ok(())
}

fn update_language(document: &mut Document, fields: &FieldSet) -> Result<()> {
    let language = fields.value(FieldSlot::Language).trim();
    let catalog = document.catalog_mut().context("无法访问 PDF Catalog")?;
    if language.is_empty() {
        catalog.remove(b"Lang");
    } else {
        catalog.set("Lang", text_string(language));
    }
    Ok(())
}

pub fn save(work_path: &Path, output_path: &Path, fields: &FieldSet) -> Result<SaveOutput> {
    let mut document = Document::load(work_path).context("无法读取待保存的 PDF")?;
    if document.trailer.get(b"Encrypt").is_ok() {
        bail!("PDF 已加密，已取消保存");
    }
    if has_signature(&document) {
        bail!("检测到 PDF 数字签名，已取消保存");
    }
    update_info(&mut document, fields)?;
    update_xmp(&mut document, fields)?;
    update_language(&mut document, fields)?;
    document.save(output_path).context("写入 PDF 文件失败")?;
    Ok(SaveOutput::SeparateOutput)
}
