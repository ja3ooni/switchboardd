/// Strips oversized diffs and tool schemas, and caps task text length before classification.
#[derive(Debug, Clone)]
pub struct PreRouterStripper {
    pub max_chars: usize,
    pub max_diff_lines: usize,
    pub max_schema_chars: usize,
}

impl Default for PreRouterStripper {
    fn default() -> Self {
        Self {
            max_chars: 2000,
            max_diff_lines: 12,
            max_schema_chars: 300,
        }
    }
}

impl PreRouterStripper {
    pub fn new(max_chars: usize, max_diff_lines: usize, max_schema_chars: usize) -> Self {
        Self {
            max_chars,
            max_diff_lines,
            max_schema_chars,
        }
    }

    /// Strip oversized diffs and JSON tool schemas, then cap total characters.
    pub fn strip(&self, input: &str) -> String {
        let without_diffs = self.strip_oversized_diffs(input);
        let without_schemas = self.strip_oversized_schemas(&without_diffs);
        cap_chars(without_schemas.trim(), self.max_chars)
    }

    fn strip_oversized_diffs(&self, input: &str) -> String {
        let mut out = Vec::new();
        let mut in_diff = false;
        let mut diff_lines: Vec<&str> = Vec::new();

        for line in input.lines() {
            if line.starts_with("diff --git ") || (!in_diff && line.starts_with("@@ ")) {
                if in_diff {
                    flush_diff(&mut out, &diff_lines, self.max_diff_lines);
                    diff_lines.clear();
                }
                in_diff = true;
                diff_lines.push(line);
            } else if in_diff {
                let is_diff_line = line.starts_with('+')
                    || line.starts_with('-')
                    || line.starts_with(' ')
                    || line.starts_with("@@")
                    || line.starts_with("index ")
                    || line.starts_with("--- ")
                    || line.starts_with("+++ ");
                if is_diff_line {
                    diff_lines.push(line);
                } else {
                    flush_diff(&mut out, &diff_lines, self.max_diff_lines);
                    diff_lines.clear();
                    in_diff = false;
                    out.push(line.to_string());
                }
            } else {
                out.push(line.to_string());
            }
        }

        if in_diff {
            flush_diff(&mut out, &diff_lines, self.max_diff_lines);
        }

        out.join("\n")
    }

    fn strip_oversized_schemas(&self, input: &str) -> String {
        let mut result = String::with_capacity(input.len());
        let mut remaining = input;

        while let Some(start) = remaining.find("```json") {
            result.push_str(&remaining[..start]);
            let after_fence = &remaining[start + 7..];
            if let Some(end) = after_fence.find("```") {
                let block = &after_fence[..end];
                if block.len() > self.max_schema_chars
                    && (block.contains("\"properties\"")
                        || block.contains("\"parameters\"")
                        || block.contains("\"type\""))
                {
                    result.push_str("[tool_schema_stripped]");
                } else {
                    result.push_str("```json");
                    result.push_str(block);
                    result.push_str("```");
                }
                remaining = &after_fence[end + 3..];
            } else {
                result.push_str(&remaining[start..]);
                remaining = "";
                break;
            }
        }
        result.push_str(remaining);
        result
    }
}

fn flush_diff(out: &mut Vec<String>, diff_lines: &[&str], max_diff_lines: usize) {
    if diff_lines.len() > max_diff_lines {
        out.push("[diff_stripped]".to_string());
    } else {
        for l in diff_lines {
            out.push((*l).to_string());
        }
    }
}

fn cap_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let truncated: String = text.chars().take(max_chars).collect();
    truncated
}
