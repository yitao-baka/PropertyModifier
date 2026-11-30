use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use tempfile::{Builder, TempPath};

use super::filesystem;
use super::model::FileAttributes;
use super::util::unique_backup_path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveOutput {
    ModifiedCopy,
    SeparateOutput,
}

#[derive(Debug)]
pub struct SaveResult {
    pub backup_path: Option<PathBuf>,
}

fn temp_with_suffix(parent: &Path, target: &Path) -> Result<TempPath> {
    let extension = target
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default();
    let suffix = if extension.is_empty() {
        String::new()
    } else {
        format!(".{extension}")
    };
    let file = Builder::new()
        .prefix(".property-modifier-")
        .suffix(&suffix)
        .tempfile_in(parent)
        .context("无法创建临时文件")?;
    Ok(file.into_temp_path())
}

pub fn transform_and_replace<F>(
    source: &Path,
    target: &Path,
    attributes: FileAttributes,
    transform: F,
) -> Result<SaveResult>
where
    F: FnOnce(&Path, &Path) -> Result<SaveOutput>,
{
    if !source.is_file() {
        bail!("源文件不存在：{}", source.display());
    }
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    if !parent.is_dir() {
        bail!("目标目录不存在：{}", parent.display());
    }

    let work_path = temp_with_suffix(parent, target)?;
    fs::copy(source, &work_path).context("无法创建待修改的文件副本")?;
    let output_path = temp_with_suffix(parent, target)?;

    let selected = match transform(&work_path, &output_path)? {
        SaveOutput::ModifiedCopy => work_path,
        SaveOutput::SeparateOutput => output_path,
    };

    let size = fs::metadata(&selected)
        .with_context(|| format!("无法读取输出文件：{}", selected.display()))?
        .len();
    if size == 0 {
        bail!("写入结果为空，已取消保存");
    }

    let original_creation = if target.exists() {
        fs::metadata(target)
            .ok()
            .and_then(|metadata| metadata.created().ok())
    } else {
        None
    };

    let mut backup_path = None;
    if target.exists() {
        let backup = unique_backup_path(target);
        fs::copy(target, &backup)
            .with_context(|| format!("无法创建备份文件：{}", backup.display()))?;
        backup_path = Some(backup);
        filesystem::clear_readonly(target).context("无法解除目标文件的只读属性")?;
    }

    if let Err(error) = selected.persist(target) {
        if target.exists() {
            let _ = filesystem::apply_attributes(target, attributes);
        }
        bail!("无法替换目标文件：{}", error.error);
    }

    filesystem::apply_attributes(target, attributes).context("文件已保存，但更新文件属性失败")?;
    if let Some(created) = original_creation {
        let _ = filesystem::restore_creation_time(target, created);
    }
    Ok(SaveResult { backup_path })
}
