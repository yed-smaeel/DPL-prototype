use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::{self, Write};
use std::process::Command;
use tempfile::NamedTempFile;
use crossterm::{
    cursor, execute,
    event::{self, Event, KeyCode, MouseEvent, MouseButton, MouseEventKind},
    style::{Print, Stylize},
    terminal::{self, ClearType},
    QueueableCommand,
};

#[derive(Debug, Clone)]
struct Block {
    language: String,
    content: String,
}

struct Compiler {
    state: HashMap<String, String>,
    dependencies: HashSet<String>,
}

impl Compiler {
    fn new() -> Self {
        Self {
            state: HashMap::new(),
            dependencies: HashSet::new(),
        }
    }

    fn parse_blocks(&self, input: &str) -> Vec<Block> {
        let mut blocks = Vec::new();
        let mut current_lang = String::new();
        let mut current_content = Vec::new();

        for line in input.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("#[") && trimmed.ends_with("]") {
                if !current_lang.is_empty() {
                    blocks.push(Block {
                        language: current_lang.clone(),
                        content: current_content.join("\n"),
                    });
                    current_content.clear();
                }
                current_lang = trimmed[2..trimmed.len() - 1].to_string();
            } else {
                current_content.push(line);
            }
        }

        if !current_lang.is_empty() {
            blocks.push(Block {
                language: current_lang,
                content: current_content.join("\n"),
            });
        }

        blocks
    }

    fn process(&mut self, blocks: Vec<Block>) -> String {
        let mut output = String::new();

        for block in blocks {
            let lang = block.language.as_str();
            output.push_str(&format!("#[{}]\n", lang));
            
            match lang {
                "python" => {
                    self.extract_python_state(&block.content);
                    output.push_str(&block.content);
                }
                "c" => {
                    output.push_str(&self.inject_c_headers());
                    output.push_str(&self.inject_c_state());
                    output.push_str(&block.content);
                }
                "rust" => {
                    output.push_str(&self.inject_rust_state());
                    output.push_str(&block.content);
                }
                _ => output.push_str(&block.content),
            }
            output.push_str("\n\n");
        }

        output.trim_end().to_string()
    }

    fn extract_python_state(&mut self, content: &str) {
        for line in content.lines() {
            if let Some((name, value)) = self.parse_primitive_assignment(line) {
                self.state.insert(name, value);
            }
            // Simple dependency detection
            if line.contains(".split(") {
                self.dependencies.insert("split".to_string());
            }
        }
    }

    fn parse_primitive_assignment(&self, line: &str) -> Option<(String, String)> {
        let parts: Vec<&str> = line.split('=').collect();
        if parts.len() == 2 {
            let name = parts[0].trim().to_string();
            let value = parts[1].trim().to_string();
            
            // Check if value is a literal (starts with quote or is a number)
            let is_literal = value.starts_with('"') || value.starts_with('\'') || 
                             value.chars().all(|c| c.is_numeric() || c == '.' || c == '-');
            
            if is_literal && !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                return Some((name, value));
            }
        }
        None
    }

    fn inject_c_headers(&self) -> String {
        let mut headers = String::from("#include <stdio.h>\n#include <string.h>\n#include <stdlib.h>\n");
        if self.dependencies.contains("split") {
            headers.push_str("\n// Auto-injected string splitter\nvoid dpl_split(char* src, const char* delim) {\n    char* temp = strdup(src);\n    char* token = strtok(temp, delim);\n    while (token != NULL) {\n        printf(\"Token: %s\\n\", token);\n        token = strtok(NULL, delim);\n    }\n    free(temp);\n}\n");
        }
        headers.push('\n');
        headers
    }

    fn inject_c_state(&self) -> String {
        let mut injection = String::new();
        let mut sorted_keys: Vec<_> = self.state.keys().collect();
        sorted_keys.sort();

        for name in sorted_keys {
            let value = &self.state[name];
            let c_type = if value.starts_with('"') { "char*" } else { "int" };
            injection.push_str(&format!("{} {} = {};\n", c_type, name, value));
        }
        if !injection.is_empty() { injection.push('\n'); }
        injection
    }

    fn inject_rust_state(&self) -> String {
        let mut injection = String::new();
        let mut sorted_keys: Vec<_> = self.state.keys().collect();
        sorted_keys.sort();

        for name in sorted_keys {
            let value = &self.state[name];
            if value.starts_with('"') || value.starts_with('\'') {
                injection.push_str(&format!("const {}: &str = {};\n", name, value));
            } else if value.contains('.') {
                injection.push_str(&format!("const {}: f64 = {};\n", name, value));
            } else {
                injection.push_str(&format!("const {}: i32 = {};\n", name, value));
            }
        }
        if !injection.is_empty() { injection.push('\n'); }
        injection
    }
}

struct InteractiveSuite {
    compiler: Compiler,
    input_buffer: String,
    output_lines: Vec<String>,
    running: bool,
}

impl InteractiveSuite {
    fn new() -> Self {
        Self {
            compiler: Compiler::new(),
            input_buffer: String::new(),
            output_lines: Vec::new(),
            running: true,
        }
    }

    fn run(&mut self) -> io::Result<()> {
        terminal::enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, terminal::EnterAlternateScreen, event::EnableMouseCapture)?;

        while self.running {
            self.draw(&mut stdout)?;
            if let Event::Mouse(mouse_event) = event::read()? {
                self.handle_mouse(mouse_event);
            } else if let Event::Key(key_event) = event::read()? {
                self.handle_key(key_event);
            }
        }

        execute!(stdout, event::DisableMouseCapture, terminal::LeaveAlternateScreen)?;
        terminal::disable_raw_mode()?;
        Ok(())
    }

    fn draw(&self, stdout: &mut io::Stdout) -> io::Result<()> {
        let (width, height) = terminal::size()?;
        let split_y = (height as f32 * 0.6) as u16;

        stdout.queue(terminal::Clear(ClearType::All))?;

        // Draw Input Pane (Top 60%)
        stdout.queue(cursor::MoveTo(0, 0))?;
        stdout.queue(Print("--- INPUT PANE (60%) ---".bold().blue()))?;
        
        let lines: Vec<&str> = self.input_buffer.lines().collect();
        for (i, line) in lines.iter().enumerate() {
            if i as u16 + 1 < split_y {
                stdout.queue(cursor::MoveTo(0, i as u16 + 1))?;
                stdout.queue(Print(line))?;
            }
        }
        
        // Draw buttons
        stdout.queue(cursor::MoveTo(width - 25, 0))?;
        stdout.queue(Print("[RUN]".green()))?;
        stdout.queue(Print("  "))?;
        stdout.queue(Print("[CLEAR]".yellow()))?;
        stdout.queue(Print("  "))?;
        stdout.queue(Print("[QUIT]".red()))?;

        // Draw Divider
        stdout.queue(cursor::MoveTo(0, split_y))?;
        stdout.queue(Print("=".repeat(width as usize).magenta()))?;

        // Draw Output Pane (Bottom 40%)
        stdout.queue(cursor::MoveTo(0, split_y + 1))?;
        stdout.queue(Print("--- OUTPUT PANE (40%) ---".bold().green()))?;

        let out_start_y = split_y + 2;
        for (i, line) in self.output_lines.iter().rev().enumerate() {
            if out_start_y + (i as u16) < height {
                stdout.queue(cursor::MoveTo(0, out_start_y + i as u16))?;
                stdout.queue(Print(line))?;
            }
        }

        // Position cursor at end of input
        let last_line_len = lines.last().map(|l| l.len()).unwrap_or(0);
        let cursor_y = lines.len().max(1) as u16;
        if cursor_y < split_y {
            stdout.queue(cursor::MoveTo(last_line_len as u16, cursor_y))?;
        }

        stdout.flush()?;
        Ok(())
    }

    fn handle_mouse(&mut self, event: MouseEvent) {
        if event.kind == MouseEventKind::Down(MouseButton::Left) {
            let (width, _) = terminal::size().unwrap_or((80, 24));
            let x = event.column;
            let y = event.row;

            if y == 0 {
                if x >= width - 25 && x < width - 20 {
                    self.execute_run("c"); // Default to C for click
                } else if x >= width - 18 && x < width - 11 {
                    self.execute_clear();
                } else if x >= width - 9 && x < width - 3 {
                    self.running = false;
                }
            }
        }
    }

    fn handle_key(&mut self, event: event::KeyEvent) {
        match event.code {
            KeyCode::Char(c) => {
                self.input_buffer.push(c);
            }
            KeyCode::Enter => {
                let last_line = self.input_buffer.lines().last().unwrap_or("").to_string();
                if last_line.starts_with(':') {
                    self.handle_command(&last_line);
                } else {
                    self.input_buffer.push('\n');
                    // Automatically update state if it's a python-like assignment
                    self.compiler.extract_python_state(&last_line);
                }
            }
            KeyCode::Backspace => {
                self.input_buffer.pop();
            }
            KeyCode::Esc => {
                self.running = false;
            }
            _ => {}
        }
    }

    fn handle_command(&mut self, cmd: &str) {
        let parts: Vec<&str> = cmd.split_whitespace().collect();
        if parts.is_empty() { return; }

        match parts[0] {
            ":run" => {
                let lang = parts.get(1).unwrap_or(&"c");
                self.execute_run(lang);
            }
            ":clear" => {
                self.execute_clear();
            }
            ":state" => {
                let mut state_str = String::from("Current State: ");
                let mut keys: Vec<_> = self.compiler.state.keys().collect();
                keys.sort();
                for k in keys {
                    state_str.push_str(&format!("{}={} ", k, self.compiler.state[k]));
                }
                self.output_lines.push(state_str);
            }
            ":how" => {
                if let Some(dep) = parts.get(1) {
                    self.explain_how(dep);
                } else {
                    self.output_lines.push("Usage: :how <dependency> (e.g., :how split)".to_string());
                }
            }
            ":quit" => {
                self.running = false;
            }
            _ => {
                self.output_lines.push(format!("Unknown command: {}", parts[0]));
            }
        }
        // Remove the command from input buffer
        if let Some(pos) = self.input_buffer.rfind(':') {
            self.input_buffer.truncate(pos);
        }
    }

    fn execute_run(&mut self, lang: &str) {
        self.output_lines.push(format!("Running in {}...", lang));
        
        let blocks = self.compiler.parse_blocks(&self.input_buffer);
        let mut target_content = String::new();
        for b in blocks {
            if b.language == lang {
                target_content = b.content;
                break;
            }
        }

        if target_content.is_empty() {
             self.output_lines.push(format!("No #[{}] block found.", lang));
             return;
        }

        match lang {
            "c" => {
                let mut full_code = self.compiler.inject_c_headers();
                full_code.push_str(&self.compiler.inject_c_state());
                full_code.push_str(&target_content);

                match self.run_c(&full_code) {
                    Ok(output) => self.output_lines.push(format!("C Output:\n{}", output)),
                    Err(e) => self.output_lines.push(format!("C Error: {}", e)),
                }
            }
            "rust" => {
                let mut full_code = self.compiler.inject_rust_state();
                full_code.push_str(&target_content);

                match self.run_rust(&full_code) {
                    Ok(output) => self.output_lines.push(format!("Rust Output:\n{}", output)),
                    Err(e) => self.output_lines.push(format!("Rust Error: {}", e)),
                }
            }
            "python" => {
                match self.run_python(&target_content) {
                    Ok(output) => self.output_lines.push(format!("Python Output:\n{}", output)),
                    Err(e) => self.output_lines.push(format!("Python Error: {}", e)),
                }
            }
            _ => {
                self.output_lines.push(format!("Execution not supported for {}", lang));
            }
        }
    }

    fn run_c(&self, code: &str) -> io::Result<String> {
        let mut temp_file = NamedTempFile::new()?;
        write!(temp_file, "{}", code)?;
        let path = temp_file.path().to_str().unwrap();

        let compile_status = Command::new("gcc")
            .arg(path)
            .arg("-o")
            .arg(".dpl_temp_c")
            .status()?;

        if !compile_status.success() {
            return Ok("Compilation failed".to_string());
        }

        let output = Command::new("./.dpl_temp_c").output()?;
        let _ = fs::remove_file(".dpl_temp_c");
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    fn run_rust(&self, code: &str) -> io::Result<String> {
        let mut temp_file = NamedTempFile::new()?;
        write!(temp_file, "{}", code)?;
        let path = temp_file.path().to_str().unwrap();

        let compile_status = Command::new("rustc")
            .arg(path)
            .arg("-o")
            .arg(".dpl_temp_rust")
            .status()?;

        if !compile_status.success() {
            return Ok("Compilation failed".to_string());
        }

        let output = Command::new("./.dpl_temp_rust").output()?;
        let _ = fs::remove_file(".dpl_temp_rust");
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    fn run_python(&self, code: &str) -> io::Result<String> {
        let output = Command::new("python3")
            .arg("-c")
            .arg(code)
            .output()?;
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    fn execute_clear(&mut self) {
        self.compiler = Compiler::new();
        self.input_buffer.clear();
        self.output_lines.clear();
        self.output_lines.push("Session reset.".to_string());
    }

    fn explain_how(&mut self, dependency: &str) {
        match dependency {
            "split" => {
                self.output_lines.push("How 'split' is translated:".to_string());
                self.output_lines.push("1. C: Injects 'dpl_split' using strtok and strdup.".to_string());
                self.output_lines.push("2. Rust: Uses native '.split()' and '.collect::<Vec<_>>()'.".to_string());
            }
            _ => {
                self.output_lines.push(format!("No explanation for '{}'", dependency));
            }
        }
    }
}

fn main() -> io::Result<()> {
    let args: Vec<String> = env::args().collect();
    
    if args.iter().any(|arg| arg == "-i" || arg == "--interactive") {
        let mut suite = InteractiveSuite::new();
        suite.run()?;
    } else {
        let input = if args.len() > 1 && !args[1].starts_with('-') {
            fs::read_to_string(&args[1]).expect("Failed to read input file")
        } else {
            r#"#[python]
text = "10,20,30,40"
tokens = text.split(",")

#[c]
int main() {
    dpl_split(text, ",");
    return 0;
}

#[rust]
fn main() {
    let tokens: Vec<&str> = text.split(",").collect();
    println!("{:?}", tokens);
}"#.to_string()
        };

        let mut compiler = Compiler::new();
        let blocks = compiler.parse_blocks(&input);
        let result = compiler.process(blocks);

        println!("{}", result);
    }
    
    Ok(())
}
