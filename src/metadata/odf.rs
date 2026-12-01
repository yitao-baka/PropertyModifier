use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};

use super::model::{
    CustomProperty, CustomValueKind, FieldSet, FieldSlot, FormatKind, FormatReadResult,
};
use super::util::{local_datetime_to_rfc3339, rfc3339_to_display, xml_escape};
use super::xml;
use super::ziputil;

const META_PART: &str = "meta.xml";
const MANIFEST_PART: &str = "META-INF/manifest.xml";
const SIGNATURES_PART: &str = "META-INF/documentsignatures.xml";

const OFFICE_NS: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const META_NS: &str = "urn:oasis:names:tc:opendocument:xmlns:meta:1.0";
const DC_NS: &str = "http://purl.org/dc/elements/1.1/";

fn read_meta_text(path: &Path) -> Result<Option<String>> {
    let Some(bytes) = ziputil::read_entry(path, META_PART)? else {
        return Ok(None);
    };
    Ok(Some(
        String::from_utf8(bytes).context("ODF meta.xml 不是 UTF-8 XML")?,
    ))
}

fn meta_node<'a, 'input>(
    document: &'a roxmltree::Document<'input>,
) -> Result<roxmltree::Node<'a, 'input>> {
    let root = document.root_element();
    let meta_container = xml::child(root, OFFICE_NS, "meta")
        .ok_or_else(|| anyhow!("ODF meta.xml 缺少 office:meta 节点"))?;
    Ok(meta_container)
}

fn child_text(meta_container: roxmltree::Node<'_, '_>, namespace: &str, local: &str) -> String {
    xml::child(meta_container, namespace, local)
        .map(xml::text)
        .unwrap_or_default()
}

fn read_meta(xml_text: &str, fields: &mut FieldSet) -> Result<Vec<CustomProperty>> {
    let document = xml::parse(xml_text).context("解析 ODF meta.xml 失败")?;
    let meta_container = meta_node(&document)?;
    fields.set_value(FieldSlot::Title, child_text(meta_container, DC_NS, "title"));
    fields.set_value(
        FieldSlot::Subject,
        child_text(meta_container, DC_NS, "subject"),
    );
    fields.set_value(
        FieldSlot::Comments,
        child_text(meta_container, DC_NS, "description"),
    );
    fields.set_value(
        FieldSlot::Language,
        child_text(meta_container, DC_NS, "language"),
    );
    fields.set_value(
        FieldSlot::Actor,
        child_text(meta_container, META_NS, "initial-creator"),
    );
    fields.set_value(
        FieldSlot::Version,
        child_text(meta_container, META_NS, "editing-cycles"),
    );
    fields.set_value(
        FieldSlot::Created,
        rfc3339_to_display(&child_text(meta_container, META_NS, "creation-date")),
    );
    fields.set_value(
        FieldSlot::Modified,
        rfc3339_to_display(&child_text(meta_container, DC_NS, "date")),
    );
    fields.set_value(
        FieldSlot::Extended1,
        child_text(meta_container, META_NS, "generator"),
    );
    fields.set_value(
        FieldSlot::Extended2,
        child_text(meta_container, META_NS, "editing-duration"),
    );

    let author = child_text(meta_container, DC_NS, "creator");
    if !author.is_empty() {
        fields.set_value(FieldSlot::Author, author);
    }

    let keywords = xml::children(meta_container, META_NS, "keyword")
        .map(xml::text)
        .filter(|keyword| !keyword.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    fields.set_value(FieldSlot::Keywords, keywords);

    fields.disable(FieldSlot::Category, "类别");
    fields.disable(FieldSlot::Extended3, "文档版本");
    fields.disable(FieldSlot::Link, "超链接基址");
    fields.set_readonly(
        FieldSlot::Extended1,
        "生成器",
        fields.value(FieldSlot::Extended1).to_string(),
    );
    fields.set_readonly(
        FieldSlot::Extended2,
        "编辑时长",
        fields.value(FieldSlot::Extended2).to_string(),
    );
    fields.disable(FieldSlot::Status, "内容状态");

    let custom = xml::children(meta_container, META_NS, "user-defined")
        .filter_map(|node| {
            let name = node
                .attribute((META_NS, "name"))
                .or_else(|| node.attribute("name"))?
                .trim()
                .to_string();
            if name.is_empty() {
                return None;
            }
            Some(CustomProperty::new(
                name,
                xml::text(node),
                CustomValueKind::Text,
            ))
        })
        .collect();

    Ok(custom)
}

pub fn read(path: &Path, _format: FormatKind) -> Result<FormatReadResult> {
    let entries = ziputil::entry_names(path).context("文件不是有效的 ODF 包")?;
    let signed = entries.iter().any(|name| name == SIGNATURES_PART);
    let encrypted = match ziputil::read_entry(path, MANIFEST_PART)? {
        Some(bytes) => String::from_utf8_lossy(&bytes).contains("encryption-data"),
        None => false,
    };

    let meta_text =
        read_meta_text(path)?.ok_or_else(|| anyhow!("ODF 文件缺少 meta.xml，无法读取属性"))?;
    let mut fields = FieldSet::document_standard();
    let custom = read_meta(&meta_text, &mut fields).context("读取 ODF 属性失败")?;

    let mut read_only_reason = None;
    if encrypted {
        read_only_reason =
            Some("该 ODF 文件包含加密内容，当前版本只读取文件属性，不执行写回。".into());
    } else if signed {
        read_only_reason =
            Some("检测到 ODF 数字签名。修改元数据会使签名失效，因此文件以只读方式打开。".into());
    }
    let editable = read_only_reason.is_none();

    Ok(FormatReadResult {
        write_notice: None,
        fields,
        custom,
        custom_enabled: editable,
        editable,
        read_only_reason,
        warning: None,
    })
}

fn date_value(value: &str, label: &str) -> Result<String> {
    if value.trim().is_empty() {
        return Ok(String::new());
    }
    local_datetime_to_rfc3339(value)
        .ok_or_else(|| anyhow!("{label}格式无效，请使用 YYYY-MM-DD HH:MM"))
}

fn split_keywords(value: &str) -> Vec<String> {
    value
        .split(|character| matches!(character, ',' | '，' | ';' | '；'))
        .map(str::trim)
        .filter(|keyword| !keyword.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn update_meta(
    xml_text: &str,
    fields: &FieldSet,
    custom: &[CustomProperty],
    update_custom: bool,
) -> Result<String> {
    let document = xml::parse(xml_text).context("解析 ODF meta.xml 失败")?;
    let meta_container = meta_node(&document)?;
    let mut edits = Vec::new();
    let mut inserts = Vec::new();

    let mut apply = |namespace: &str, local: &str, qualified: &str, value: String| -> Result<()> {
        if let Some(node) = xml::child(meta_container, namespace, local) {
            edits.push(xml::replace_leaf_text(xml_text, node, &value)?);
        } else if !value.is_empty() {
            inserts.push(format!("<{qualified}>{}</{qualified}>", xml_escape(&value)));
        }
        Ok(())
    };

    apply(
        DC_NS,
        "title",
        "dc:title",
        fields.value(FieldSlot::Title).to_string(),
    )?;
    apply(
        DC_NS,
        "subject",
        "dc:subject",
        fields.value(FieldSlot::Subject).to_string(),
    )?;
    apply(
        DC_NS,
        "creator",
        "dc:creator",
        fields.value(FieldSlot::Author).to_string(),
    )?;
    apply(
        DC_NS,
        "description",
        "dc:description",
        fields.value(FieldSlot::Comments).to_string(),
    )?;
    apply(
        DC_NS,
        "language",
        "dc:language",
        fields.value(FieldSlot::Language).to_string(),
    )?;
    apply(
        META_NS,
        "initial-creator",
        "meta:initial-creator",
        fields.value(FieldSlot::Actor).to_string(),
    )?;
    apply(
        META_NS,
        "editing-cycles",
        "meta:editing-cycles",
        fields.value(FieldSlot::Version).to_string(),
    )?;
    apply(
        META_NS,
        "creation-date",
        "meta:creation-date",
        date_value(fields.value(FieldSlot::Created), "创建时间")?,
    )?;
    apply(
        DC_NS,
        "date",
        "dc:date",
        date_value(fields.value(FieldSlot::Modified), "修改时间")?,
    )?;
    drop(apply);

    for node in xml::children(meta_container, META_NS, "keyword") {
        edits.push(xml::delete_node(node));
    }
    let mut keyword_fragments = String::new();
    for keyword in split_keywords(fields.value(FieldSlot::Keywords)) {
        keyword_fragments.push_str(&format!(
            "<meta:keyword>{}</meta:keyword>",
            xml_escape(&keyword)
        ));
    }

    if update_custom {
        for node in xml::children(meta_container, META_NS, "user-defined") {
            edits.push(xml::delete_node(node));
        }
        for property in custom {
            let name = property.name.trim();
            if name.is_empty() || property.value.trim().is_empty() {
                continue;
            }
            keyword_fragments.push_str(&format!(
                "<meta:user-defined meta:name=\"{}\">{}</meta:user-defined>",
                xml_escape(name),
                xml_escape(property.value.trim())
            ));
        }
    }

    let edited = xml::apply_edits(xml_text, edits)?;
    let reparsed = xml::parse(&edited).context("更新后的 ODF meta.xml 无效")?;
    let new_meta = meta_node(&reparsed)?;
    let fragments = format!("{}{}", inserts.join(""), keyword_fragments);
    xml::insert_inside_node(&edited, new_meta, &fragments)
}

pub fn save(
    work_path: &Path,
    output_path: &Path,
    fields: &FieldSet,
    custom: &[CustomProperty],
    update_custom: bool,
) -> Result<()> {
    let entries = ziputil::entry_names(work_path)?;
    if entries.iter().any(|name| name == SIGNATURES_PART) {
        bail!("该 ODF 文件包含数字签名，已取消保存");
    }
    if let Some(manifest) = ziputil::read_entry(work_path, MANIFEST_PART)? {
        if String::from_utf8_lossy(&manifest).contains("encryption-data") {
            bail!("该 ODF 文件包含加密内容，已取消保存");
        }
    }

    let meta_text =
        read_meta_text(work_path)?.ok_or_else(|| anyhow!("ODF 文件缺少 meta.xml，无法保存属性"))?;
    let updated = update_meta(&meta_text, fields, custom, update_custom)?;
    let mut mutations = HashMap::new();
    mutations.insert(META_PART.to_string(), updated.into_bytes());
    ziputil::rewrite_zip(work_path, output_path, &mutations, &[])
}
