use std::ops::Range;

use anyhow::{Context, Result, anyhow};
use roxmltree::Node;

use super::util::xml_escape;

#[derive(Debug)]
pub struct XmlEdit {
    pub range: Range<usize>,
    pub replacement: String,
}

pub fn parse(xml: &str) -> Result<roxmltree::Document<'_>> {
    roxmltree::Document::parse(xml).context("XML 结构无效")
}

pub fn child<'a, 'input>(
    parent: Node<'a, 'input>,
    namespace_uri: &str,
    local_name: &str,
) -> Option<Node<'a, 'input>> {
    parent.children().find(|node| {
        node.is_element()
            && node.tag_name().name() == local_name
            && node.tag_name().namespace() == Some(namespace_uri)
    })
}

pub fn children<'a, 'input>(
    parent: Node<'a, 'input>,
    namespace_uri: &str,
    local_name: &str,
) -> impl Iterator<Item = Node<'a, 'input>> {
    parent.children().filter(move |node| {
        node.is_element()
            && node.tag_name().name() == local_name
            && node.tag_name().namespace() == Some(namespace_uri)
    })
}

pub fn text(node: Node<'_, '_>) -> String {
    node.text().unwrap_or_default().trim().to_string()
}

pub fn replace_leaf_text(xml: &str, node: Node<'_, '_>, value: &str) -> Result<XmlEdit> {
    if let Some(text_node) = node.children().find(|child| child.is_text()) {
        return Ok(XmlEdit {
            range: text_node.range(),
            replacement: xml_escape(value),
        });
    }

    if node.children().any(|child| child.is_element()) {
        return Err(anyhow!(
            "元素 {} 仍包含子元素，不能作为文本字段直接替换",
            node.tag_name().name()
        ));
    }

    let range = node.range();
    let raw = &xml[range.clone()];
    let open_end = raw.find('>').ok_or_else(|| anyhow!("元素缺少结束尖括号"))?;
    let qualified_name = raw[1..]
        .split(|character: char| character.is_whitespace() || character == '>' || character == '/')
        .next()
        .unwrap_or_default();
    if qualified_name.is_empty() {
        return Err(anyhow!("无法解析元素名称"));
    }

    let open_tag = &raw[..=open_end];
    if open_tag.trim_end().ends_with("/>") {
        let without_slash = open_tag
            .trim_end()
            .strip_suffix("/>")
            .ok_or_else(|| anyhow!("无法解析自闭合元素"))?;
        let replacement = format!(
            "{}>{}</{}>",
            without_slash,
            xml_escape(value),
            qualified_name
        );
        return Ok(XmlEdit { range, replacement });
    }

    let close_start = raw.rfind("</").ok_or_else(|| anyhow!("元素缺少结束标签"))?;
    Ok(XmlEdit {
        range: range.start + open_end + 1..range.start + close_start,
        replacement: xml_escape(value),
    })
}

pub fn insertion_before_root_close(xml: &str) -> Result<usize> {
    let document = parse(xml)?;
    let root = document.root_element();
    let range = root.range();
    let closing = xml[..range.end]
        .rfind("</")
        .ok_or_else(|| anyhow!("根元素缺少结束标签"))?;
    Ok(closing)
}

pub fn apply_edits(xml: &str, mut edits: Vec<XmlEdit>) -> Result<String> {
    edits.sort_by_key(|edit| edit.range.start);
    for pair in edits.windows(2) {
        if pair[0].range.end > pair[1].range.start {
            return Err(anyhow!("XML 修改范围发生重叠"));
        }
    }

    let mut output = xml.to_string();
    for edit in edits.into_iter().rev() {
        if edit.range.start > output.len() || edit.range.end > output.len() {
            return Err(anyhow!("XML 修改范围超出文档长度"));
        }
        output.replace_range(edit.range, &edit.replacement);
    }
    Ok(output)
}

pub fn insert_xml_fragments(xml: &str, fragments: &str) -> Result<String> {
    if fragments.is_empty() {
        return Ok(xml.to_string());
    }
    let index = insertion_before_root_close(xml)?;
    let mut output = String::with_capacity(xml.len() + fragments.len());
    output.push_str(&xml[..index]);
    output.push_str(fragments);
    output.push_str(&xml[index..]);
    Ok(output)
}

pub fn insert_inside_node(xml: &str, node: Node<'_, '_>, fragments: &str) -> Result<String> {
    if fragments.is_empty() {
        return Ok(xml.to_string());
    }
    let range = node.range();
    let raw = &xml[range.clone()];
    let open_end = raw.find('>').ok_or_else(|| anyhow!("元素缺少结束尖括号"))?;
    if raw[..=open_end].trim_end().ends_with("/>") {
        return Err(anyhow!("不能向自闭合元素内部插入内容"));
    }
    let close_start = raw.rfind("</").ok_or_else(|| anyhow!("元素缺少结束标签"))?;
    let index = range.start + close_start;
    let mut output = String::with_capacity(xml.len() + fragments.len());
    output.push_str(&xml[..index]);
    output.push_str(fragments);
    output.push_str(&xml[index..]);
    Ok(output)
}

pub fn delete_node(node: Node<'_, '_>) -> XmlEdit {
    XmlEdit {
        range: node.range(),
        replacement: String::new(),
    }
}
