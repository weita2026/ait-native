//! A pipe read is not a credential boundary. Retain only bounded syntax state;
//! the caller keeps the untouched native bytes separately.
use crate::cli_result::SECRET_TEXT_OPTIONS;

#[derive(Default)]
enum State {
    #[default]
    Text,
    OptionName(String),
    AwaitValue,
    Value {
        quote: Option<char>,
        escaped: bool,
    },
    Colon,
    ColonSlash,
    Authority(String),
    DiscardAuthority,
}

pub(super) struct StreamRedactor {
    state: State,
    boundary: bool,
    utf8_tail: Vec<u8>,
}

impl Default for StreamRedactor {
    fn default() -> Self {
        Self {
            state: State::Text,
            boundary: true,
            utf8_tail: Vec::new(),
        }
    }
}

impl StreamRedactor {
    pub(super) fn push(&mut self, bytes: &[u8]) -> String {
        let mut buffer = std::mem::take(&mut self.utf8_tail);
        buffer.extend_from_slice(bytes);
        let mut remaining = buffer.as_slice();
        let mut output = String::new();
        while !remaining.is_empty() {
            match std::str::from_utf8(remaining) {
                Ok(text) => {
                    self.text(text, &mut output);
                    break;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    self.text(
                        std::str::from_utf8(&remaining[..valid]).unwrap(),
                        &mut output,
                    );
                    remaining = &remaining[valid..];
                    match error.error_len() {
                        Some(invalid) => {
                            self.character('\u{fffd}', &mut output);
                            remaining = &remaining[invalid..];
                        }
                        None => {
                            self.utf8_tail.extend_from_slice(remaining);
                            break;
                        }
                    }
                }
            }
        }
        output
    }

    pub(super) fn finish(&mut self) -> String {
        let mut output = String::new();
        if !self.utf8_tail.is_empty() {
            self.utf8_tail.clear();
            self.character('\u{fffd}', &mut output);
        }
        match std::mem::take(&mut self.state) {
            State::OptionName(name) => output.push_str(&name),
            State::Colon => output.push(':'),
            State::ColonSlash => output.push_str(":/"),
            State::Authority(authority) => Self::authority(&authority, true, &mut output),
            _ => {}
        }
        output
    }

    fn text(&mut self, text: &str, output: &mut String) {
        for character in text.chars() {
            self.character(character, output);
        }
    }

    fn emit(&mut self, text: &str, output: &mut String) {
        output.push_str(text);
        if let Some(last) = text.chars().next_back() {
            self.boundary =
                last.is_whitespace() || matches!(last, '\'' | '"' | '`' | '(' | '\u{fffd}');
        }
    }

    fn authority_end(character: char) -> bool {
        character.is_whitespace() || matches!(character, '/' | '?' | '#' | '\'' | '"' | '`')
    }

    fn authority(authority: &str, unfinished: bool, output: &mut String) {
        if let Some(at) = authority.rfind('@') {
            output.push_str("[REDACTED]@");
            output.push_str(&authority[at + 1..]);
        } else if unfinished || authority.contains(':') {
            // An unterminated authority, including user:password without its
            // final @host, cannot safely be released as a hostname.
            output.push_str("[REDACTED]");
        } else {
            output.push_str(authority);
        }
    }

    fn character(&mut self, character: char, output: &mut String) {
        loop {
            match std::mem::take(&mut self.state) {
                State::Text => {
                    if character == '-' && self.boundary {
                        self.state = State::OptionName("-".into());
                    } else if character == ':' {
                        self.state = State::Colon;
                    } else {
                        self.emit(character.encode_utf8(&mut [0; 4]), output);
                    }
                }
                State::OptionName(mut name) => {
                    let lower = name.to_ascii_lowercase();
                    if SECRET_TEXT_OPTIONS.contains(&lower.as_str())
                        && (character == '=' || character.is_whitespace())
                    {
                        self.emit(&name, output);
                        self.emit(character.encode_utf8(&mut [0; 4]), output);
                        self.state = State::AwaitValue;
                    } else {
                        let mut candidate = lower;
                        candidate.push(character.to_ascii_lowercase());
                        if SECRET_TEXT_OPTIONS
                            .iter()
                            .any(|option| option.starts_with(&candidate))
                        {
                            name.push(character);
                            self.state = State::OptionName(name);
                        } else {
                            self.emit(&name, output);
                            continue;
                        }
                    }
                }
                State::AwaitValue => {
                    if character.is_whitespace() || character == '=' {
                        self.emit(character.encode_utf8(&mut [0; 4]), output);
                        self.state = State::AwaitValue;
                    } else {
                        output.push_str("[REDACTED]");
                        self.state = State::Value {
                            quote: None,
                            escaped: false,
                        };
                        continue;
                    }
                }
                State::Value {
                    mut quote,
                    mut escaped,
                } => {
                    if escaped {
                        escaped = false;
                    } else if character == '\\' && quote != Some('\'') {
                        escaped = true;
                    } else if let Some(delimiter) = quote {
                        if character == delimiter {
                            quote = None;
                        }
                    } else if character.is_whitespace() {
                        continue;
                    } else if matches!(character, '\'' | '"' | '`') {
                        quote = Some(character);
                    }
                    self.state = State::Value { quote, escaped };
                }
                State::Colon if character == '/' => self.state = State::ColonSlash,
                State::Colon => {
                    self.emit(":", output);
                    continue;
                }
                State::ColonSlash if character == '/' => {
                    self.emit("://", output);
                    self.state = State::Authority(String::new());
                }
                State::ColonSlash => {
                    self.emit(":/", output);
                    continue;
                }
                State::Authority(mut authority) => {
                    if Self::authority_end(character) {
                        Self::authority(&authority, false, output);
                        continue;
                    } else if authority.len() + character.len_utf8() > 4096 {
                        output.push_str("[REDACTED]");
                        self.state = State::DiscardAuthority;
                    } else {
                        authority.push(character);
                        self.state = State::Authority(authority);
                    }
                }
                State::DiscardAuthority => {
                    if Self::authority_end(character) {
                        continue;
                    }
                    self.state = State::DiscardAuthority;
                }
            }
            break;
        }
    }
}
