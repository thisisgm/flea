// flea --clip: the terminal and test seam over the clipboard; shape errors belong to usage() in main.rs.
use super::control;
use super::own;
use super::reply;

pub fn get() -> i32 {
    match super::get() {
        Ok(got) => {
            println!("{}", reply::reply_get(Ok(&got)));
            0
        }
        Err(e) => {
            println!("{}", reply::reply_get(Err(e.as_str())));
            2
        }
    }
}

pub fn set(op: &str) -> i32 {
    let input = match own::read_capped_stdin() {
        Ok(input) => input,
        Err(e) => {
            eprintln!("flea: {}", e);
            return 2;
        }
    };
    let paths = match own::nul_paths(&input) {
        Ok(paths) => paths,
        Err(e) => {
            eprintln!("flea: {}", e);
            return 2;
        }
    };
    match super::set(op, &paths) {
        Ok(token) => {
            println!("{}", token);
            0
        }
        Err(e) => {
            eprintln!("flea: {}", e);
            2
        }
    }
}

pub fn clear(token: &str) -> i32 {
    if token.is_empty() {
        eprintln!("flea: the token names the copy to clear");
        return 2;
    }
    let result = if super::use_x11(None) {
        super::x11::clear(token)
    } else {
        control::clear(token, None)
    };
    match result {
        Ok(cleared) => {
            println!("{}", reply::reply_clear(Ok(cleared)));
            0
        }
        Err(e) => {
            println!("{}", reply::reply_clear(Err(e.as_str())));
            2
        }
    }
}
