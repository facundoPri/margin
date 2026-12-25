//! Editing commands on a text and a selection, through the desktop editor's
//! `Buffer`. Undo stays in the Android editor, so a buffer lives for one
//! command.

use serde_json::{Value, json};

use crate::buffer::{BlockCommand, Buffer, InlineCommand, ItemDrop};

fn buffer(text: &str, anchor: usize, head: usize) -> Buffer {
    let mut buffer = Buffer::new(text);
    let (anchor, head) = (
        buffer.offset_from_utf16(anchor),
        buffer.offset_from_utf16(head),
    );
    buffer.set_selection(anchor, head);
    buffer
}

/// The buffer as the editor reads it back.
fn state(buffer: &Buffer) -> Value {
    json!({
        "text": buffer.text(),
        "anchor": buffer.offset_to_utf16(buffer.anchor()),
        "head": buffer.offset_to_utf16(buffer.cursor()),
    })
}

/// Runs `command`; `arg` is a line number or a text, for those that take one.
pub fn command(
    text: &str,
    (anchor, head): (usize, usize),
    command: &str,
    arg: &Value,
) -> Result<Value, String> {
    let mut b = buffer(text, anchor, head);
    match command {
        "newline" => b.newline(),
        "indent" => b.indent(),
        "outdent" => b.outdent(),
        "bold" => b.toggle_inline(InlineCommand::Bold),
        "italic" => b.toggle_inline(InlineCommand::Italic),
        "code" => b.toggle_inline(InlineCommand::Code),
        "strike" => b.toggle_inline(InlineCommand::Strike),
        "heading1" => b.toggle_block(BlockCommand::Heading(1)),
        "heading2" => b.toggle_block(BlockCommand::Heading(2)),
        "heading3" => b.toggle_block(BlockCommand::Heading(3)),
        "body" => b.clear_heading(),
        "bullet" => b.toggle_block(BlockCommand::Bullet),
        "ordered" => b.toggle_block(BlockCommand::Ordered),
        "task" => b.toggle_block(BlockCommand::Task),
        "quote" => b.toggle_block(BlockCommand::Quote),
        "codeblock" => b.toggle_code_block(),
        "link" => b.insert_link(),
        "toggle" => {
            let line = arg
                .as_u64()
                .map_or_else(|| b.line_of(b.cursor()), |line| line as usize);
            b.toggle_task(line);
        }
        "line" => b.insert_line(arg.as_str().ok_or("line: expected a text")?),
        _ => return Err(format!("unknown command {command:?}")),
    }
    Ok(state(&b))
}

/// Where the list item on line `dragged` lands for a pointer over `target`.
pub fn resolve_drop(
    text: &str,
    dragged: usize,
    target: usize,
    y_fraction: f32,
    x_past_text: bool,
) -> Value {
    let blocks = margin_markdown::code_blocks(&margin_markdown::parse_document(text));
    match Buffer::new(text).resolve_drop(dragged, target, y_fraction, x_past_text, &blocks) {
        Some(ItemDrop::Nest { under, indent }) => {
            json!({ "nest": true, "line": under, "before": under + 1, "indent": indent })
        }
        Some(ItemDrop::Sibling { before, indent }) => {
            json!({ "nest": false, "line": before, "before": before, "indent": indent })
        }
        None => Value::Null,
    }
}

/// Moves the list item on line `dragged` to a drop from [`resolve_drop`].
pub fn move_item(
    text: &str,
    (anchor, head): (usize, usize),
    dragged: usize,
    (nest, line, indent): (bool, usize, usize),
) -> Value {
    let mut b = buffer(text, anchor, head);
    let drop = if nest {
        ItemDrop::Nest {
            under: line,
            indent,
        }
    } else {
        ItemDrop::Sibling {
            before: line,
            indent,
        }
    };
    b.move_list_item(dragged, drop);
    state(&b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(text: &str, at: usize, name: &str) -> (String, u64) {
        let out = command(text, (at, at), name, &Value::Null).unwrap();
        (
            out["text"].as_str().unwrap().to_owned(),
            out["head"].as_u64().unwrap(),
        )
    }

    #[test]
    fn enter_continues_and_ends_a_task_list() {
        assert_eq!(
            run("- [x] ñandú", 11, "newline"),
            ("- [x] ñandú\n- [ ] ".into(), 18)
        );
        assert_eq!(run("- [ ] a\n- [ ] ", 14, "newline").0, "- [ ] a\n");
    }

    #[test]
    fn formatting_uses_utf16_offsets() {
        assert_eq!(run("🧮 math", 4, "bold").0, "🧮 **math**");
        assert_eq!(run("a", 1, "heading2").0, "## a");
    }

    #[test]
    fn a_dragged_item_moves_with_its_children() {
        let text = "- a\n  - b\n- c";
        let drop = resolve_drop(text, 0, 2, 0.9, false);
        assert_eq!(drop["before"], 3);
        let moved = move_item(text, (0, 0), 0, (false, 3, 0));
        assert_eq!(moved["text"], "- c\n- a\n  - b");
        assert_eq!(resolve_drop(text, 0, 1, 0.5, false), Value::Null);
    }
}
