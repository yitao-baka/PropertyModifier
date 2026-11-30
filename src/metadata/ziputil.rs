use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use anyhow::{Context, Result};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub fn read_entry(path: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    let file = File::open(path).with_context(|| format!("无法打开 ZIP: {}", path.display()))?;
    let mut archive = ZipArchive::new(file).context("ZIP 结构无效")?;
    match archive.by_name(name) {
        Ok(mut entry) => {
            let mut data = Vec::with_capacity(entry.size() as usize);
            entry.read_to_end(&mut data).context("读取 ZIP 条目失败")?;
            Ok(Some(data))
        }
        Err(zip::result::ZipError::FileNotFound) => Ok(None),
        Err(error) => Err(error).context("读取 ZIP 条目失败"),
    }
}

pub fn entry_names(path: &Path) -> Result<Vec<String>> {
    let file = File::open(path).with_context(|| format!("无法打开 ZIP: {}", path.display()))?;
    let mut archive = ZipArchive::new(file).context("ZIP 结构无效")?;
    let mut names = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let entry = archive.by_index(index).context("读取 ZIP 目录失败")?;
        names.push(
            entry
                .name()
                .map(|name| name.to_string())
                .unwrap_or_default(),
        );
    }
    Ok(names)
}

pub fn rewrite_zip(
    source: &Path,
    target: &Path,
    mutations: &HashMap<String, Vec<u8>>,
    additions: &[(String, Vec<u8>)],
) -> Result<()> {
    let source_file =
        File::open(source).with_context(|| format!("无法打开 ZIP: {}", source.display()))?;
    let mut archive = ZipArchive::new(source_file).context("ZIP 结构无效")?;
    let target_file =
        File::create(target).with_context(|| format!("无法创建临时文件: {}", target.display()))?;
    let mut writer = ZipWriter::new(target_file);
    let comment = String::from_utf8_lossy(archive.comment()).into_owned();
    if !comment.is_empty() {
        writer.set_comment(comment).context("复制 ZIP 注释失败")?;
    }

    for index in 0..archive.len() {
        let entry = archive.by_index(index).context("读取 ZIP 条目失败")?;
        let name = entry
            .name()
            .map(|name| name.to_string())
            .unwrap_or_default();
        if let Some(replacement) = mutations.get(&name) {
            let mut options = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Deflated)
                .last_modified_time(entry.last_modified().unwrap_or_default());
            if let Some(mode) = entry.unix_mode() {
                options = options.unix_permissions(mode);
            }
            writer
                .start_file(&name, options)
                .with_context(|| format!("写入 ZIP 条目失败: {name}"))?;
            writer.write_all(replacement).context("写入 ZIP 数据失败")?;
        } else {
            writer
                .raw_copy_file(entry)
                .with_context(|| format!("复制 ZIP 条目失败: {name}"))?;
        }
    }

    for (name, data) in additions {
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        writer
            .start_file(name, options)
            .with_context(|| format!("新增 ZIP 条目失败: {name}"))?;
        writer.write_all(data).context("写入新增 ZIP 数据失败")?;
    }

    writer.finish().context("完成 ZIP 写入失败")?;
    Ok(())
}
