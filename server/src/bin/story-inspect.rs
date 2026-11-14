use std::{env, error::Error, fs};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args_os();
    let program = args.next().unwrap_or_default();
    let path = match (args.next(), args.next()) {
        (Some(path), None) => path,
        _ => {
            return Err(format!("usage: {} <EVSC or STRL file>", program.to_string_lossy()).into())
        }
    };
    let data = fs::read(path)?;
    match data.get(..4) {
        Some(b"EVSC") => {
            for (index, command) in ayakashi_re::decode_evsc(&data)?.iter().enumerate() {
                if command.kind == 0 {
                    let number = command.parameter as u16;
                    let count = command.parameter >> 16;
                    let class = if number < 30 { "system" } else { "user" };
                    println!(
                        "{index:06} instruction {number} ({class}) args={count} debug={:#x}",
                        command.debug_offset
                    );
                } else {
                    println!(
                        "{index:06} type={} value={:#010x} debug={:#x}",
                        command.kind, command.parameter, command.debug_offset
                    );
                }
            }
        }
        Some(b"STRL") => {
            for (index, value) in ayakashi_re::decode_strl(&data)?.iter().enumerate() {
                println!("{index:06} {value:?}");
            }
        }
        _ => return Err("not an EVSC or STRL file".into()),
    }
    Ok(())
}
