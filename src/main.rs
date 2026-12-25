use std::io::{self, Read, Write};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};
use zspell::{DictBuilder, Dictionary};

const WEIGHTS: [u16; 26] = [
    5131, 1316, 2631, 2500, 7236, 921, 1973, 1513, 5657, 164, 638, 3486, 1776, 4736, 4012, 1842,
    125, 4802, 5723, 4407, 2171, 658, 599, 178, 1052, 289,
];

struct TerminalGuard {
    settings: String,
}

impl TerminalGuard {
    fn new() -> io::Result<Self> {
        Ok(TerminalGuard {
            settings: save_terminal()?,
        })
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = Command::new("stty").arg(&self.settings).status();
        print!("\x1b[0 q");
        print!("\x1b[?1049l");
        let _ = io::stdout().flush();
    }
}

fn main() -> io::Result<()> {
    let (seed, length) = settings()?;
    let (rows, cols) = terminal_size()?;
    let dict = load_dictionary();
    let guard = TerminalGuard::new()?;
    let mut string = stringgen(seed, length);

    prepare_terminal()?;
    let score = game(&mut string, rows, cols, &dict)?;
    drop(guard);
    println!("Score: {score}");
    Ok(())
}

fn save_terminal() -> io::Result<String> {
    let x = Command::new("stty")
        .arg("-g")
        .stdin(Stdio::inherit())
        .output()?;

    Ok((String::from_utf8_lossy(&x.stdout)).trim().to_string())
}

fn terminal_size() -> io::Result<(usize, usize)> {
    let out = Command::new("stty")
        .arg("size")
        .stdin(Stdio::inherit())
        .output()?;

    let text = String::from_utf8_lossy(&out.stdout);
    let mut numbers = text.split_whitespace().map(|s| s.parse::<usize>().ok());
    let rows = numbers.next().flatten().filter(|&r| r > 0).unwrap_or(24);
    let cols = numbers.next().flatten().filter(|&c| c > 0).unwrap_or(80);

    Ok((rows, cols))
}

fn prepare_terminal() -> io::Result<()> {
    print!("\x1b[?1049h");
    print!("\x1b[4 q");
    io::stdout().flush()?;

    Command::new("stty").arg("raw").arg("-echo").status()?;

    Ok(())
}

fn game(
    string: &mut String,
    mut rows: usize,
    mut cols: usize,
    dict: &Dictionary,
) -> io::Result<usize> {
    let mut pos = 0;
    let mut top = 0;
    let mut string_length = string.len();
    let mut buffer_1 = [0u8];
    let mut buffer_2 = [0u8; 2];
    let mut selections: Vec<(usize, usize)> = Vec::new();
    let mut pending: Option<usize> = None;
    let mut score = 0;

    draw(string, top, rows, cols, &selections, pending)?;
    loop {
        let mut redraw = false;
        place_cursor(pos, cols, top)?;
        io::stdin().read_exact(&mut buffer_1)?;

        let size = terminal_size()?;
        let resized = size != (rows, cols);
        if resized {
            (rows, cols) = size;
        }
        match buffer_1 {
            [27] => {
                io::stdin().read_exact(&mut buffer_2)?;
                match buffer_2 {
                    // Right
                    [91, 67] => {
                        if pos + 1 < string_length {
                            pos += 1;
                        }
                    }

                    // Left
                    [91, 68] => pos = pos.saturating_sub(1),

                    // Up
                    [91, 65] => {
                        if pos >= cols {
                            pos -= cols;
                        }
                    }

                    // Down
                    [91, 66] if (pos / cols < (string_length.saturating_sub(1)) / cols) => {
                        pos = (pos + cols).min(string_length.saturating_sub(1))
                    }

                    _ => (),
                }
            }
            [b'q'] | [3] => break,
            [b'z'] => {
                if let Some(start) = pending {
                    selections.push((start.min(pos), start.max(pos)));
                    merge(&mut selections);
                    pending = None;
                } else {
                    pending = Some(pos);
                }
                redraw = true;
            }
            [b'x'] => {
                if let Some(i) = selections.iter().position(|&(s, e)| s <= pos && pos <= e) {
                    selections.remove(i);
                    redraw = true;
                }
            }
            [b'r'] => {
                selections.clear();
                redraw = true;
            }
            [b'c'] if !selections.is_empty() => {
                let mut word = String::new();
                for &(s, e) in selections.iter() {
                    word.push_str(&string[s..=e]);
                }
                if dict.check_word(&word) {
                    score += scoring(&selections, &word);
                    for &(s, e) in selections.iter().rev() {
                        string.drain(s..=e);
                    }

                    string_length = string.len();
                    selections.clear();
                    pending = None;
                    pos = pos.min(string.len().saturating_sub(1));
                    redraw = true;
                } else {
                    print!("\x07");
                    io::stdout().flush()?;
                }
            }
            _ => (),
        }
        let row = pos / cols;
        let old_top = top;
        if row < top {
            top = row;
        } else if row >= top + rows {
            top = row - rows + 1;
        }
        if top != old_top || resized || redraw {
            draw(string, top, rows, cols, &selections, pending)?;
        }
    }
    Ok(score)
}

fn xorshift64(mut seed: u64) -> u64 {
    seed ^= seed << 13;
    seed ^= seed >> 7;
    seed ^= seed << 17;
    seed
}

fn weigh(seed: u64) -> u8 {
    let mut shifted: u16 = (seed >> 48) as u16;
    for (i, x) in WEIGHTS.iter().enumerate() {
        if shifted >= *x {
            shifted -= *x;
        } else {
            return i as u8;
        }
    }
    unreachable!()
}

fn stringgen(initialseed: u64, stringsize: usize) -> String {
    let mut string = String::with_capacity(stringsize);
    let mut seed = initialseed;

    for _ in 0..stringsize {
        seed = xorshift64(seed);
        string.push((b'a' + weigh(seed)) as char);
    }

    string
}
fn merge(selections: &mut Vec<(usize, usize)>) {
    selections.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();

    for &(s, e) in selections.iter() {
        if let Some(last) = merged.last_mut()
            && s <= last.1.saturating_add(1)
        {
            last.1 = last.1.max(e);
        } else {
            merged.push((s, e));
        }
    }
    *selections = merged;
}

fn draw(
    string: &str,
    top: usize,
    rows: usize,
    cols: usize,
    selections: &[(usize, usize)],
    pending: Option<usize>,
) -> io::Result<()> {
    let start = top * cols;
    let end = string.len().min((top + rows) * cols);
    let visible = &string[start..end];

    let mut out = String::new();
    out.push_str("\x1b[2J\x1b[H");

    // 0 = normal 1 = selection 2 = pending
    let mut state: u8 = 0;
    for (i, c) in visible.chars().enumerate() {
        let index = start + i;

        let want: u8 = if pending == Some(index) {
            2
        } else if selections.iter().any(|&(s, e)| s <= index && index <= e) {
            1
        } else {
            0
        };
        if want != state {
            out.push_str(match want {
                1 => "\x1b[0m\x1b[7m",
                2 => "\x1b[0m\x1b[43m\x1b[30m",
                _ => "\x1b[0m",
            });
            state = want;
        }
        out.push(c);
    }
    if state != 0 {
        out.push_str("\x1b[0m");
    }

    print!("{out}");
    io::stdout().flush()?;
    Ok(())
}

fn ask(prompt: &str) -> io::Result<Option<u64>> {
    print!("{prompt}");
    io::stdout().flush()?;

    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().parse().ok())
}

fn settings() -> io::Result<(u64, usize)> {
    let seed = ask("Seed (Enter = random): ")?
        .unwrap_or_else(time_seed)
        .max(1);
    let length = ask("Length (Enter = 2500): ")?.map_or(2500, |n| (n as usize).clamp(1, 100_000));
    Ok((seed, length))
}

fn place_cursor(pos: usize, cols: usize, top: usize) -> io::Result<()> {
    print!("\x1b[{};{}H", ((pos / cols) - top) + 1, (pos % cols) + 1);
    io::stdout().flush()?;
    Ok(())
}

fn time_seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
        | 1
}

fn load_dictionary() -> Dictionary {
    let aff = include_str!("../dict/index.aff");
    let dic = include_str!("../dict/index.dic");

    DictBuilder::new()
        .config_str(aff)
        .dict_str(dic)
        .build()
        .expect("dictionary failed to build")
}

fn scoring(sel: &[(usize, usize)], word: &str) -> usize {
    let (Some(first), Some(last)) = (sel.first(), sel.last()) else {
        return 0;
    };
    let span = last.1 - first.0 + 1;
    word.len() * word.len() * 10 / span
}
