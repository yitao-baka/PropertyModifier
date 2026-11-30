use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};

use super::model::{
    CustomProperty, CustomValueKind, FieldSet, FieldSlot, FormatKind, FormatReadResult,
};
use super::util::{local_datetime_to_utc_display, rfc3339_to_display, xml_escape};
use super::xml;
use super::ziputil;

const CORE_PART: &str = "docProps/core.xml";
const APP_PART: &str = "docProps/app.xml";
const CUSTOM_PART: &str = "docProps/custom.xml";
const CONTENT_TYPES: &str = "[Content_Types].xml";
const ROOT_RELS: &str = "_rels/.rels";

const DC_NS: &str = "http://purl.org/dc/elements/1.1/";
const DCTERMS_NS: &str = "http://purl.org/dc/terms/";
const CP_NS: &str = "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
const APP_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
const VT_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes";
const CUSTOM_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties";
const REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";

const REL_CORE: &str =
    "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties";
const REL_APP: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties";
const REL_CUSTOM: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/custom-properties";
const CT_CORE: &str = "application/vnd.openxmlformats-package.core-properties+xml";
const CT_APP: &str = "application/vnd.openxmlformats-officedocument.extended-properties+xml";
const CT_CUSTOM: &str = "application/vnd.openxmlformats-officedocument.custom-properties+xml";

fn read_part(path: &Path, part: &str) -> Result<Option<String>> {
    let Some(bytes) = ziputil::read_entry(path, part)? else {
        return Ok(None);
    };
    Ok(Some(
        String::from_utf8(bytes).with_context(|| format!("{part} 不是 UTF-8 XML"))?,
    ))
}

fn node_value(document: &roxmltree::Document<'_>, namespace: &str, local: &str) -> String {
    let root = document.root_element();
    xml::child(root, namespace, local)
        .map(xml::text)
        .unwrap_or_default()
}

fn read_core(xml_text: &str, fields: &mut FieldSet) -> Result<()> {
    let document = xml::parse(xml_text).context("解析 docProps/core.xml 失败")?;
    fields.set_value(FieldSlot::Title, node_value(&document, DC_NS, "title"));
    fields.set_value(FieldSlot::Subject, node_value(&document, DC_NS, "subject"));
    fields.set_value(FieldSlot::Author, node_value(&document, DC_NS, "creator"));
    fields.set_value(
        FieldSlot::Keywords,
        node_value(&document, CP_NS, "keywords"),
    );
    fields.set_value(
        FieldSlot::Comments,
        node_value(&document, DC_NS, "description"),
    );
    fields.set_value(
        FieldSlot::Category,
        node_value(&document, CP_NS, "category"),
    );
    fields.set_value(
        FieldSlot::Actor,
        node_value(&document, CP_NS, "lastModifiedBy"),
    );
    fields.set_value(FieldSlot::Version, node_value(&document, CP_NS, "revision"));
    fields.set_value(
        FieldSlot::Status,
        node_value(&document, CP_NS, "contentStatus"),
    );
    fields.set_value(
        FieldSlot::Language,
        node_value(&document, DC_NS, "language"),
    );
    fields.set_value(
        FieldSlot::Created,
        rfc3339_to_display(&node_value(&document, DCTERMS_NS, "created")),
    );
    fields.set_value(
        FieldSlot::Modified,
        rfc3339_to_display(&node_value(&document, DCTERMS_NS, "modified")),
    );
    Ok(())
}

fn read_app(xml_text: &str, fields: &mut FieldSet) -> Result<()> {
    let document = xml::parse(xml_text).context("解析 docProps/app.xml 失败")?;
    fields.set_value(
        FieldSlot::Extended1,
        node_value(&document, APP_NS, "Company"),
    );
    fields.set_value(
        FieldSlot::Extended2,
        node_value(&document, APP_NS, "Manager"),
    );
    fields.set_value(
        FieldSlot::Link,
        node_value(&document, APP_NS, "HyperlinkBase"),
    );
    let app_version = node_value(&document, APP_NS, "AppVersion");
    if app_version.is_empty() {
        fields.disable(FieldSlot::Extended3, "应用版本");
    } else {
        fields.set_readonly(FieldSlot::Extended3, "应用版本", app_version);
    }
    Ok(())
}

fn kind_from_vt(local: &str) -> CustomValueKind {
    match local {
        "i1" | "i2" | "i4" | "i8" | "ui1" | "ui2" | "ui4" | "ui8" | "r4" | "r8" | "int"
        | "uint" | "decimal" | "cy" => CustomValueKind::Number,
        "bool" => CustomValueKind::Boolean,
        "filetime" | "date" => CustomValueKind::Date,
        "lpwstr" | "lpstr" | "bstr" => CustomValueKind::Text,
        _ => CustomValueKind::Other,
    }
}

fn read_custom(xml_text: &str) -> Result<Vec<CustomProperty>> {
    let document = xml::parse(xml_text).context("解析 docProps/custom.xml 失败")?;
    let root = document.root_element();
    let mut properties = Vec::new();
    for node in root.children().filter(|node| {
        node.is_element()
            && node.tag_name().name() == "property"
            && node.tag_name().namespace() == Some(CUSTOM_NS)
    }) {
        let name = node
            .attribute("name")
            .unwrap_or_default()
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let Some(value_node) = node.children().find(|child| child.is_element()) else {
            continue;
        };
        let kind = kind_from_vt(value_node.tag_name().name());
        let mut value = xml::text(value_node);
        if kind == CustomValueKind::Boolean {
            value = if value.eq_ignore_ascii_case("true") || value == "1" {
                "是".into()
            } else {
                "否".into()
            };
        } else if kind == CustomValueKind::Date {
            value = rfc3339_to_display(&value);
        }
        properties.push(CustomProperty::new(name, value, kind));
    }
    Ok(properties)
}

pub fn read(path: &Path, _format: FormatKind) -> Result<FormatReadResult> {
    let entries = ziputil::entry_names(path).context("文件不是有效的 Office Open XML 包")?;
    let signed = entries
        .iter()
        .any(|name| name.starts_with("_xmlsignatures/") || name == "_xmlsignatures");

    let mut fields = FieldSet::document_standard();
    let mut warnings = Vec::new();
    let mut custom_enabled = true;

    match read_part(path, CORE_PART)? {
        Some(text) => {
            read_core(&text, &mut fields).context("读取 Word/Excel/PowerPoint 核心属性失败")?
        }
        None => warnings.push("缺少 docProps/core.xml，保存时会补全标准核心属性。".to_string()),
    }
    match read_part(path, APP_PART)? {
        Some(text) => read_app(&text, &mut fields).context("读取 Office 扩展属性失败")?,
        None => warnings.push("缺少 docProps/app.xml，扩展属性将在保存时补建。".to_string()),
    }

    let mut custom = Vec::new();
    match read_part(path, CUSTOM_PART)? {
        Some(text) => match read_custom(&text) {
            Ok(properties) => custom = properties,
            Err(error) => {
                custom_enabled = false;
                warnings.push(format!("自定义属性无法解析，已禁用编辑：{error}"));
            }
        },
        None => {
            if !entries.iter().any(|name| name == "docProps/custom.xml") {
                custom_enabled = true;
            }
        }
    }

    let read_only_reason = signed.then(|| {
        "检测到 Office 数字签名。修改任何属性都会使签名失效，因此该文件以只读方式打开。".to_string()
    });
    let editable = read_only_reason.is_none();
    if !editable {
        custom_enabled = false;
    }

    Ok(FormatReadResult {
        write_notice: None,
        fields,
        custom,
        custom_enabled,
        editable,
        read_only_reason,
        warning: (!warnings.is_empty()).then(|| warnings.join("  ")),
    })
}

fn ensure_core_starttag(xml_text: &str) -> String {
    let mut additions = String::new();
    if !xml_text.contains("xmlns:cp=") {
        additions.push_str(&format!(" xmlns:cp=\"{CP_NS}\""));
    }
    if !xml_text.contains("xmlns:dc=") {
        additions.push_str(&format!(" xmlns:dc=\"{DC_NS}\""));
    }
    if !xml_text.contains("xmlns:dcterms=") {
        additions.push_str(&format!(" xmlns:dcterms=\"{DCTERMS_NS}\""));
    }
    if !xml_text.contains("xmlns:xsi=") {
        additions.push_str(" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"");
    }
    if additions.is_empty() {
        return xml_text.to_string();
    }
    let mut output = xml_text.to_string();
    if let Some(start) = output.find("<cp:coreProperties") {
        if let Some(relative_end) = output[start..].find('>') {
            let end = start + relative_end;
            let insertion = if output[..end].trim_end().ends_with('/') {
                end - 1
            } else {
                end
            };
            output.insert_str(insertion, &additions);
        }
    }
    output
}

fn update_core_text(xml_text: &str, fields: &FieldSet) -> Result<String> {
    let xml_text = ensure_core_starttag(xml_text);
    let document = xml::parse(&xml_text).context("解析核心属性 XML 失败")?;
    let root = document.root_element();
    let mut edits = Vec::new();
    let mut inserts = Vec::new();

    let mut apply = |namespace: &str,
                     local: &str,
                     value: String,
                     qualified: &str,
                     date: bool|
     -> Result<()> {
        if let Some(node) = xml::child(root, namespace, local) {
            edits.push(xml::replace_leaf_text(&xml_text, node, &value)?);
        } else if !value.is_empty() {
            let attribute = if date {
                " xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:type=\"dcterms:W3CDTF\""
            } else {
                ""
            };
            inserts.push(format!(
                "<{qualified}{attribute}>{}</{qualified}>",
                xml_escape(&value)
            ));
        }
        Ok(())
    };

    apply(
        DC_NS,
        "title",
        fields.value(FieldSlot::Title).to_string(),
        "dc:title",
        false,
    )?;
    apply(
        DC_NS,
        "subject",
        fields.value(FieldSlot::Subject).to_string(),
        "dc:subject",
        false,
    )?;
    apply(
        DC_NS,
        "creator",
        fields.value(FieldSlot::Author).to_string(),
        "dc:creator",
        false,
    )?;
    apply(
        CP_NS,
        "keywords",
        fields.value(FieldSlot::Keywords).to_string(),
        "cp:keywords",
        false,
    )?;
    apply(
        DC_NS,
        "description",
        fields.value(FieldSlot::Comments).to_string(),
        "dc:description",
        false,
    )?;
    apply(
        CP_NS,
        "category",
        fields.value(FieldSlot::Category).to_string(),
        "cp:category",
        false,
    )?;
    apply(
        CP_NS,
        "lastModifiedBy",
        fields.value(FieldSlot::Actor).to_string(),
        "cp:lastModifiedBy",
        false,
    )?;
    apply(
        CP_NS,
        "revision",
        fields.value(FieldSlot::Version).to_string(),
        "cp:revision",
        false,
    )?;
    apply(
        CP_NS,
        "contentStatus",
        fields.value(FieldSlot::Status).to_string(),
        "cp:contentStatus",
        false,
    )?;
    apply(
        DC_NS,
        "language",
        fields.value(FieldSlot::Language).to_string(),
        "dc:language",
        false,
    )?;

    let created = date_value(fields.value(FieldSlot::Created), "创建时间")?;
    let modified = date_value(fields.value(FieldSlot::Modified), "修改时间")?;
    apply(DCTERMS_NS, "created", created, "dcterms:created", true)?;
    apply(DCTERMS_NS, "modified", modified, "dcterms:modified", true)?;

    drop(apply);
    let edited = xml::apply_edits(&xml_text, edits)?;
    if inserts.is_empty() {
        Ok(edited)
    } else {
        xml::insert_xml_fragments(&edited, &inserts.join(""))
    }
}

fn date_value(value: &str, label: &str) -> Result<String> {
    if value.trim().is_empty() {
        return Ok(String::new());
    }
    local_datetime_to_utc_display(value)
        .ok_or_else(|| anyhow!("{label}格式无效，请使用 YYYY-MM-DD HH:MM"))
}

fn ensure_app_starttag(xml_text: &str) -> String {
    if xml_text.contains(
        "xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"",
    ) || xml_text.contains(
        "xmlns='http://schemas.openxmlformats.org/officeDocument/2006/extended-properties'",
    ) {
        return xml_text.to_string();
    }
    let mut output = xml_text.to_string();
    if let Some(start) = output.find("<Properties") {
        if let Some(relative_end) = output[start..].find('>') {
            let end = start + relative_end;
            let insertion = if output[..end].trim_end().ends_with('/') {
                end - 1
            } else {
                end
            };
            output.insert_str(insertion, &format!(" xmlns=\"{APP_NS}\""));
        }
    }
    output
}

fn update_app_text(xml_text: &str, fields: &FieldSet) -> Result<String> {
    let xml_text = ensure_app_starttag(xml_text);
    let document = xml::parse(&xml_text).context("解析扩展属性 XML 失败")?;
    let root = document.root_element();
    let mut edits = Vec::new();
    let mut inserts = Vec::new();

    for (local, value) in [
        ("Company", fields.value(FieldSlot::Extended1).to_string()),
        ("Manager", fields.value(FieldSlot::Extended2).to_string()),
        ("HyperlinkBase", fields.value(FieldSlot::Link).to_string()),
    ] {
        if let Some(node) = xml::child(root, APP_NS, local) {
            edits.push(xml::replace_leaf_text(&xml_text, node, &value)?);
        } else if !value.is_empty() {
            inserts.push(format!("<{local}>{}</{local}>", xml_escape(&value)));
        }
    }

    let edited = xml::apply_edits(&xml_text, edits)?;
    if inserts.is_empty() {
        Ok(edited)
    } else {
        xml::insert_xml_fragments(&edited, &inserts.join(""))
    }
}

fn parse_boolean(value: &str, label: &str) -> Result<bool> {
    match value.trim().to_ascii_lowercase().as_str() {
        "是" | "true" | "1" | "yes" => Ok(true),
        "否" | "false" | "0" | "no" => Ok(false),
        _ => bail!("{label}必须填写“是”或“否”"),
    }
}

fn build_custom_xml(properties: &[CustomProperty]) -> Result<String> {
    let mut body = String::new();
    let mut pid = 2u32;
    for property in properties {
        let name = property.name.trim();
        if name.is_empty() {
            continue;
        }
        let value = property.value.trim();
        if value.is_empty() {
            continue;
        }
        let value_xml = match property.kind {
            CustomValueKind::Text | CustomValueKind::Other => {
                format!("<vt:lpwstr>{}</vt:lpwstr>", xml_escape(value))
            }
            CustomValueKind::Number => {
                let number: f64 = value
                    .parse()
                    .with_context(|| format!("自定义属性“{name}”不是有效数字"))?;
                format!("<vt:r8>{number}</vt:r8>")
            }
            CustomValueKind::Boolean => {
                let boolean = parse_boolean(value, &format!("自定义属性“{name}”"))?;
                format!(
                    "<vt:bool>{}</vt:bool>",
                    if boolean { "true" } else { "false" }
                )
            }
            CustomValueKind::Date => {
                let date = local_datetime_to_utc_display(value)
                    .ok_or_else(|| anyhow!("自定义属性“{name}”的日期格式无效"))?;
                format!("<vt:filetime>{date}</vt:filetime>")
            }
        };
        body.push_str(&format!(
            "<property fmtid=\"{{D5CDD505-2E9C-101B-9397-08002B2CF9AE}}\" pid=\"{pid}\" name=\"{}\">{value_xml}</property>",
            xml_escape(name)
        ));
        pid += 1;
    }
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Properties xmlns=\"{CUSTOM_NS}\" xmlns:vt=\"{VT_NS}\">{body}</Properties>"
    ))
}

fn new_core_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <cp:coreProperties xmlns:cp=\"{CP_NS}\" xmlns:dc=\"{DC_NS}\" xmlns:dcterms=\"{DCTERMS_NS}\" xmlns:dcmitype=\"http://purl.org/dc/dcmitype/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"></cp:coreProperties>"
    )
}

fn new_app_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <Properties xmlns=\"{APP_NS}\" xmlns:vt=\"{VT_NS}\"></Properties>"
    )
}

fn max_relationship_id(xml_text: &str) -> u32 {
    let Ok(document) = xml::parse(xml_text) else {
        return 0;
    };
    document
        .descendants()
        .filter_map(|node| node.attribute("Id"))
        .filter_map(|id| id.strip_prefix("rId"))
        .filter_map(|id| id.parse::<u32>().ok())
        .max()
        .unwrap_or(0)
}

fn patch_relationships(xml_text: &str, relationships: &[(&str, &str)]) -> Result<String> {
    if relationships.is_empty() {
        return Ok(xml_text.to_string());
    }
    let document = xml::parse(xml_text).context("解析 _rels/.rels 失败")?;
    if document.root_element().tag_name().namespace() != Some(REL_NS) {
        bail!("_rels/.rels 的根命名空间无效");
    }
    let mut next_id = max_relationship_id(xml_text) + 1;
    let mut fragments = String::new();
    for (relationship_type, target) in relationships {
        if xml_text.contains(&format!("Target=\"{target}\"")) {
            continue;
        }
        fragments.push_str(&format!(
            "<Relationship Id=\"rId{next_id}\" Type=\"{}\" Target=\"{}\"/>",
            xml_escape(relationship_type),
            xml_escape(target)
        ));
        next_id += 1;
    }
    xml::insert_xml_fragments(xml_text, &fragments)
}

fn patch_content_types(xml_text: &str, parts: &[(&str, &str)]) -> Result<String> {
    if parts.is_empty() {
        return Ok(xml_text.to_string());
    }
    let document = xml::parse(xml_text).context("解析 [Content_Types].xml 失败")?;
    if document.root_element().tag_name().namespace() != Some(CT_NS) {
        bail!("[Content_Types].xml 的根命名空间无效");
    }
    let mut fragments = String::new();
    for (part, content_type) in parts {
        let part_name = format!("/{part}");
        if xml_text.contains(&format!("PartName=\"{part_name}\"")) {
            continue;
        }
        fragments.push_str(&format!(
            "<Override PartName=\"{}\" ContentType=\"{}\"/>",
            xml_escape(&part_name),
            xml_escape(content_type)
        ));
    }
    xml::insert_xml_fragments(xml_text, &fragments)
}

fn new_relationships_xml() -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"{REL_NS}\"></Relationships>"
    )
}

pub fn save(
    work_path: &Path,
    output_path: &Path,
    fields: &FieldSet,
    custom: &[CustomProperty],
    update_custom: bool,
) -> Result<()> {
    let mut mutations = HashMap::<String, Vec<u8>>::new();
    let mut additions = Vec::<(String, Vec<u8>)>::new();
    let mut new_parts = Vec::<(&str, &str, &str)>::new();

    match read_part(work_path, CORE_PART)? {
        Some(text) => {
            let updated = update_core_text(&text, fields)?;
            mutations.insert(CORE_PART.to_string(), updated.into_bytes());
        }
        None => {
            let updated = update_core_text(&new_core_xml(), fields)?;
            additions.push((CORE_PART.to_string(), updated.into_bytes()));
            new_parts.push((CORE_PART, CT_CORE, REL_CORE));
        }
    }

    let app_has_values = !fields.value(FieldSlot::Extended1).is_empty()
        || !fields.value(FieldSlot::Extended2).is_empty()
        || !fields.value(FieldSlot::Link).is_empty();
    match read_part(work_path, APP_PART)? {
        Some(text) => {
            let updated = update_app_text(&text, fields)?;
            mutations.insert(APP_PART.to_string(), updated.into_bytes());
        }
        None if app_has_values => {
            let updated = update_app_text(&new_app_xml(), fields)?;
            additions.push((APP_PART.to_string(), updated.into_bytes()));
            new_parts.push((APP_PART, CT_APP, REL_APP));
        }
        None => {}
    }

    if update_custom {
        match read_part(work_path, CUSTOM_PART)? {
            Some(_) => {
                let updated = build_custom_xml(custom)?;
                mutations.insert(CUSTOM_PART.to_string(), updated.into_bytes());
            }
            None if !custom.is_empty() => {
                let updated = build_custom_xml(custom)?;
                additions.push((CUSTOM_PART.to_string(), updated.into_bytes()));
                new_parts.push((CUSTOM_PART, CT_CUSTOM, REL_CUSTOM));
            }
            None => {}
        }
    }

    if !new_parts.is_empty() {
        let content_types = read_part(work_path, CONTENT_TYPES)?
            .ok_or_else(|| anyhow!("Office 包缺少 [Content_Types].xml"))?;
        let patched = patch_content_types(
            &content_types,
            &new_parts
                .iter()
                .map(|(part, content_type, _)| (*part, *content_type))
                .collect::<Vec<_>>(),
        )?;
        mutations.insert(CONTENT_TYPES.to_string(), patched.into_bytes());

        let relationships = match read_part(work_path, ROOT_RELS)? {
            Some(text) => text,
            None => new_relationships_xml(),
        };
        let patched = patch_relationships(
            &relationships,
            &new_parts
                .iter()
                .map(|(part, _, relationship_type)| (*relationship_type, *part))
                .collect::<Vec<_>>(),
        )?;
        mutations.insert(ROOT_RELS.to_string(), patched.into_bytes());
    }

    ziputil::rewrite_zip(work_path, output_path, &mutations, &additions)
}
