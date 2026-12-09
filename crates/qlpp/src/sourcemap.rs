//! 源映射：生成行号 → （源文件, 源行号）。
//!
//! JSON 由本文件手写（crate 不引入 serde_json），格式见 README：
//! ```json
//! {"version": 1, "generated": "src/main.ql", "mappings": [
//!   {"generatedLine": 1, "file": "src/main.ql", "line": 1}, ...
//! ]}
//! ```

use crate::json::json_string;

/// 单条映射：预处理输出的第 `generated_line` 行来自 `file` 的第 `line` 行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    /// 预处理输出（生成）里的 1 基行号。
    pub generated_line: usize,
    /// 源文件显示路径。
    pub file: String,
    /// 源文件里的 1 基行号。
    pub line: usize,
}

/// 整份源映射。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceMap {
    /// 格式版本，当前恒为 1。
    pub version: u32,
    /// 入口文件的显示路径。
    pub generated: String,
    /// 逐行映射，下标 0 对应生成的第 1 行。
    pub mappings: Vec<Mapping>,
}

impl SourceMap {
    pub(crate) fn new(generated: String) -> Self {
        SourceMap {
            version: 1,
            generated,
            mappings: Vec::new(),
        }
    }

    /// 追加一条映射；生成行号自动取当前行数 + 1。
    pub(crate) fn push(&mut self, file: String, line: usize) {
        let generated_line = self.mappings.len() + 1;
        self.mappings.push(Mapping {
            generated_line,
            file,
            line,
        });
    }

    /// 生成文件的总行数。
    pub fn generated_line_count(&self) -> usize {
        self.mappings.len()
    }

    /// 查生成行对应的源位置；行号越界返回 `None`。
    pub fn origin_of(&self, generated_line: usize) -> Option<(&str, usize)> {
        let mapping = self.mappings.get(generated_line.checked_sub(1)?)?;
        Some((mapping.file.as_str(), mapping.line))
    }

    /// 序列化为 JSON 文本（每行一条映射，便于 diff）。
    pub fn to_json(&self) -> String {
        let mut json = String::new();
        json.push_str("{\n");
        json.push_str(&format!("  \"version\": {},\n", self.version));
        json.push_str(&format!(
            "  \"generated\": {},\n",
            json_string(&self.generated)
        ));
        json.push_str("  \"mappings\": [\n");
        for (index, mapping) in self.mappings.iter().enumerate() {
            json.push_str(&format!(
                "    {{\"generatedLine\": {}, \"file\": {}, \"line\": {}}}",
                mapping.generated_line,
                json_string(&mapping.file),
                mapping.line
            ));
            if index + 1 < self.mappings.len() {
                json.push(',');
            }
            json.push('\n');
        }
        json.push_str("  ]\n}\n");
        json
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_generated_lines_back_to_origins() {
        let mut map = SourceMap::new("main.ql".to_string());
        map.push("main.ql".to_string(), 1);
        map.push("inc/a.qlh".to_string(), 7);
        map.push("main.ql".to_string(), 2);
        assert_eq!(map.generated_line_count(), 3);
        assert_eq!(map.origin_of(1), Some(("main.ql", 1)));
        assert_eq!(map.origin_of(2), Some(("inc/a.qlh", 7)));
        assert_eq!(map.origin_of(3), Some(("main.ql", 2)));
        assert_eq!(map.origin_of(0), None);
        assert_eq!(map.origin_of(4), None);
    }

    #[test]
    fn serializes_valid_json_shape() {
        let mut map = SourceMap::new("a\"b.ql".to_string());
        map.push("a\"b.ql".to_string(), 3);
        let json = map.to_json();
        assert!(json.starts_with("{\n  \"version\": 1,"), "{json}");
        assert!(json.contains("\"generated\": \"a\\\"b.ql\""), "{json}");
        assert!(
            json.contains("{\"generatedLine\": 1, \"file\": \"a\\\"b.ql\", \"line\": 3}"),
            "{json}"
        );
        assert!(json.trim_end().ends_with('}'), "{json}");
    }

    #[test]
    fn serializes_empty_map() {
        let json = SourceMap::new("main.ql".to_string()).to_json();
        assert!(json.contains("\"mappings\": [\n  ]"), "{json}");
    }
}
