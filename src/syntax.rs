//! Syntax highlighting module for Zing text editor.
//!
//! This module provides syntax highlighting functionality using the syntect library.

use anyhow::{Context, Result};
use egui::{Color32, text::LayoutJob, TextFormat, FontId};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use syntect::easy::HighlightLines;
use syntect::highlighting::{ThemeSet, Style};
use syntect::parsing::{SyntaxSet, SyntaxReference};

use crate::config::Theme;

/// Global syntax set - initialized once and reused
static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();

/// Global theme set - initialized once and reused
static THEME_SET: OnceLock<ThemeSet> = OnceLock::new();

/// Cache for syntax references by file extension
static SYNTAX_CACHE: OnceLock<Mutex<HashMap<String, Arc<SyntaxReference>>>> = OnceLock::new();

/// Syntax highlighter that manages syntax highlighting for text content.
pub struct SyntaxHighlighter {
    /// The syntax set containing all language definitions
    syntax_set: &'static SyntaxSet,
    /// The theme set containing color themes
    theme_set: &'static ThemeSet,
    /// Current syntax reference for the file
    syntax: Option<Arc<SyntaxReference>>,
    /// Current highlighter state
    highlighter: Option<HighlightLines<'static>>,
    /// Current theme
    current_theme: Theme,
}

impl SyntaxHighlighter {
    /// Creates a new syntax highlighter.
    pub fn new() -> Self {
        let syntax_set = SYNTAX_SET.get_or_init(|| SyntaxSet::load_defaults_newlines());
        let theme_set = THEME_SET.get_or_init(|| ThemeSet::load_defaults());
        
        Self {
            syntax_set,
            theme_set,
            syntax: None,
            highlighter: None,
            current_theme: Theme::default(),
        }
    }

    /// Sets the file type for syntax highlighting based on file path.
    pub fn set_file_type<P: AsRef<Path>>(&mut self, file_path: Option<P>) -> Result<()> {
        let syntax = if let Some(path) = file_path {
            self.detect_syntax_from_path(path.as_ref())?
        } else {
            // Default to plain text for untitled files
            Arc::new(self.syntax_set.find_syntax_plain_text().clone())
        };

        self.syntax = Some(syntax);
        self.update_highlighter()?;
        Ok(())
    }

    /// Sets the theme for syntax highlighting.
    pub fn set_theme(&mut self, theme: Theme) -> Result<()> {
        self.current_theme = theme;
        self.update_highlighter()?;
        Ok(())
    }

    /// Detects syntax from file extension with caching.
    fn detect_syntax_from_path(&self, path: &Path) -> Result<Arc<SyntaxReference>> {
        let cache = SYNTAX_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        
        if let Some(extension) = path.extension().and_then(|ext| ext.to_str()) {
            let ext_key = extension.to_lowercase();
            
            // Check cache first
            {
                let cache_guard = cache.lock().unwrap();
                if let Some(syntax_ref) = cache_guard.get(&ext_key) {
                    return Ok(Arc::clone(syntax_ref));
                }
            }
            
            // Find syntax and cache it
            let syntax = self.syntax_set
                .find_syntax_by_extension(&ext_key)
                .or_else(|| self.syntax_set.find_syntax_by_first_line(""))
                .unwrap_or_else(|| self.syntax_set.find_syntax_plain_text());
            
            let syntax_ref = Arc::new(syntax.clone());
            
            {
                let mut cache_guard = cache.lock().unwrap();
                cache_guard.insert(ext_key, Arc::clone(&syntax_ref));
            }
            
            Ok(syntax_ref)
        } else {
            // No extension, use plain text
            Ok(Arc::new(self.syntax_set.find_syntax_plain_text().clone()))
        }
    }

    /// Updates the internal highlighter with current syntax and theme.
    fn update_highlighter(&mut self) -> Result<()> {
        if let Some(syntax) = &self.syntax {
            let theme_name = match self.current_theme {
                Theme::Dark => "base16-ocean.dark",
                Theme::Light => "base16-ocean.light",
            };

            let theme = self.theme_set
                .themes
                .get(theme_name)
                .or_else(|| self.theme_set.themes.get("base16-ocean.dark"))
                .context("Failed to load syntax theme")?;

            self.highlighter = Some(HighlightLines::new(syntax, theme));
        }
        Ok(())
    }

    /// Highlights a single line of text and returns a LayoutJob for egui.
    pub fn highlight_line(&mut self, line: &str, font_id: FontId) -> Result<LayoutJob> {
        let mut job = LayoutJob::default();

        if let Some(ref mut highlighter) = self.highlighter {
            let highlighted = highlighter
                .highlight_line(line, self.syntax_set)
                .context("Failed to highlight line")?;

            for (style, text) in highlighted {
                let color = style_to_color32(style);
                job.append(
                    text,
                    0.0,
                    TextFormat {
                        font_id: font_id.clone(),
                        color,
                        ..Default::default()
                    },
                );
            }
        } else {
            // Fallback to plain text
            let color = match self.current_theme {
                Theme::Dark => Color32::from_rgb(220, 220, 220),
                Theme::Light => Color32::from_rgb(20, 20, 20),
            };
            
            job.append(
                line,
                0.0,
                TextFormat {
                    font_id,
                    color,
                    ..Default::default()
                },
            );
        }

        Ok(job)
    }

    /// Highlights multiple lines with optimizations for large files.
    /// Only highlights up to a maximum number of lines for performance.
    pub fn highlight_lines_optimized(&mut self, lines: &[&str], font_id: FontId, max_lines: usize) -> Result<LayoutJob> {
        let mut full_job = LayoutJob::default();
        let lines_to_process = lines.len().min(max_lines);
        
        for (i, line) in lines.iter().take(lines_to_process).enumerate() {
            if i > 0 {
                full_job.append("\n", 0.0, TextFormat::default());
            }
            
            if let Ok(line_job) = self.highlight_line(line, font_id.clone()) {
                // Merge the highlighted sections
                full_job.sections.extend(line_job.sections);
            } else {
                // Fallback to plain text
                let color = match self.current_theme {
                    Theme::Dark => Color32::from_rgb(220, 220, 220),
                    Theme::Light => Color32::from_rgb(20, 20, 20),
                };
                
                full_job.append(line, 0.0, TextFormat {
                    font_id: font_id.clone(),
                    color,
                    ..Default::default()
                });
            }
        }
        
        // If we truncated lines, add a notice
        if lines.len() > max_lines {
            let remaining = lines.len() - max_lines;
            full_job.append("\n", 0.0, TextFormat::default());
            full_job.append(
                &format!("... ({} more lines)", remaining),
                0.0,
                TextFormat {
                    font_id,
                    color: Color32::from_gray(128),
                    italics: true,
                    ..Default::default()
                },
            );
        }
        
        Ok(full_job)
    }

    /// Highlights multiple lines of text and returns LayoutJobs.
    pub fn highlight_lines(&mut self, lines: &[String], font_id: FontId) -> Result<Vec<LayoutJob>> {
        let mut jobs = Vec::with_capacity(lines.len());
        
        for line in lines {
            jobs.push(self.highlight_line(line, font_id.clone())?);
        }
        
        Ok(jobs)
    }

    /// Gets the current syntax name, if any.
    pub fn current_syntax_name(&self) -> Option<&str> {
        self.syntax.as_ref().map(|s| s.name.as_str())
    }

    /// Checks if syntax highlighting is available.
    pub fn is_highlighting_available(&self) -> bool {
        self.syntax.is_some() && self.highlighter.is_some()
    }
}

impl Default for SyntaxHighlighter {
    fn default() -> Self {
        Self::new()
    }
}

/// Converts a syntect Style to an egui Color32.
fn style_to_color32(style: Style) -> Color32 {
    Color32::from_rgba_premultiplied(
        style.foreground.r,
        style.foreground.g,
        style.foreground.b,
        style.foreground.a,
    )
}

impl std::fmt::Debug for SyntaxHighlighter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyntaxHighlighter")
            .field("has_syntax", &self.syntax.is_some())
            .field("has_highlighter", &self.highlighter.is_some())
            .field("current_theme", &self.current_theme)
            .finish()
    }
}

/// Gets a list of supported file extensions.
pub fn get_supported_extensions() -> Vec<String> {
    let syntax_set = SYNTAX_SET.get_or_init(|| SyntaxSet::load_defaults_newlines());
    
    let mut extensions = Vec::new();
    for syntax in syntax_set.syntaxes() {
        for ext in &syntax.file_extensions {
            if !extensions.contains(ext) {
                extensions.push(ext.clone());
            }
        }
    }
    
    extensions.sort();
    extensions
}

/// Gets a list of supported language names.
pub fn get_supported_languages() -> Vec<String> {
    let syntax_set = SYNTAX_SET.get_or_init(|| SyntaxSet::load_defaults_newlines());
    
    let mut languages: Vec<String> = syntax_set
        .syntaxes()
        .iter()
        .map(|s| s.name.clone())
        .collect();
    
    languages.sort();
    languages
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_syntax_highlighter_creation() {
        let highlighter = SyntaxHighlighter::new();
        assert!(!highlighter.is_highlighting_available());
    }

    #[test]
    fn test_file_type_detection() {
        let mut highlighter = SyntaxHighlighter::new();
        
        // Test Rust file
        let rust_path = PathBuf::from("test.rs");
        assert!(highlighter.set_file_type(Some(&rust_path)).is_ok());
        assert!(highlighter.is_highlighting_available());
        assert_eq!(highlighter.current_syntax_name(), Some("Rust"));
        
        // Test JavaScript file
        let js_path = PathBuf::from("test.js");
        assert!(highlighter.set_file_type(Some(&js_path)).is_ok());
        assert!(highlighter.is_highlighting_available());
        
        // Test unknown extension
        let unknown_path = PathBuf::from("test.unknown");
        assert!(highlighter.set_file_type(Some(&unknown_path)).is_ok());
        assert!(highlighter.is_highlighting_available());
    }

    #[test]
    fn test_theme_switching() {
        let mut highlighter = SyntaxHighlighter::new();
        let rust_path = PathBuf::from("test.rs");
        highlighter.set_file_type(Some(&rust_path)).unwrap();
        
        // Test theme switching
        assert!(highlighter.set_theme(Theme::Light).is_ok());
        assert!(highlighter.set_theme(Theme::Dark).is_ok());
    }

    #[test]
    fn test_line_highlighting() {
        let mut highlighter = SyntaxHighlighter::new();
        let rust_path = PathBuf::from("test.rs");
        highlighter.set_file_type(Some(&rust_path)).unwrap();
        
        let font_id = FontId::monospace(14.0);
        let line = "fn main() { println!(\"Hello, world!\"); }";
        
        let job = highlighter.highlight_line(line, font_id);
        assert!(job.is_ok());
        
        let job = job.unwrap();
        assert!(!job.sections.is_empty());
    }

    #[test]
    fn test_supported_extensions() {
        let extensions = get_supported_extensions();
        assert!(!extensions.is_empty());
        assert!(extensions.contains(&"rs".to_string()));
        assert!(extensions.contains(&"js".to_string()));
        assert!(extensions.contains(&"py".to_string()));
    }

    #[test]
    fn test_supported_languages() {
        let languages = get_supported_languages();
        assert!(!languages.is_empty());
        assert!(languages.contains(&"Rust".to_string()));
        assert!(languages.contains(&"JavaScript".to_string()));
        assert!(languages.contains(&"Python".to_string()));
    }
}