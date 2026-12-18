//! `sorapanel sendmail -t -i`: what PHP on Linux starts for mail(). It hands the message to the
//! panel's own mail server, which applies the same rules as for every other program.
use anyhow::{bail, Context};
use std::{io::{BufRead, BufReader, Read, Write}, net::TcpStream, time::Duration};

pub fn main(args: &[String]) -> anyhow::Result<()> {
    let (mut port, mut from, mut to, mut read) = (25u16, String::new(), vec![], false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--port" => port = it.next().context("port")?.parse()?,
            "-t" => read = true,
            "-f" | "-r" => from = it.next().context("sender")?.clone(),
            "-o" | "-F" | "-N" => { it.next(); }
            a if a.starts_with("-f") || a.starts_with("-r") => from = a[2..].into(),
            a if a.starts_with('-') => {}
            a => to.push(a.to_string()),
        }
    }
    let mut raw = vec![];
    std::io::stdin().take(50 << 20).read_to_end(&mut raw)?;
    let (msg, found, sender) = prepare(&raw);
    if read { to.extend(found) }
    if from.is_empty() { from = sender }
    if to.is_empty() { bail!("no recipient") }
    if to.iter().chain([&from]).any(|a| a.chars().any(|c| c.is_control() || c == '<' || c == '>' || c == ' ')) { bail!("an address is not valid") }

    let s = TcpStream::connect(("127.0.0.1", port)).context("the mail server is not running")?;
    s.set_read_timeout(Some(Duration::from_secs(60)))?;
    let mut r = BufReader::new(s);
    let mut say = |line: &[u8]| -> anyhow::Result<()> {
        if !line.is_empty() { r.get_mut().write_all(line)? }
        loop {
            let mut l = String::new();
            if r.read_line(&mut l)? == 0 { bail!("the mail server hung up") }
            if l.as_bytes().get(3) != Some(&b'-') {
                if !l.starts_with(['2', '3']) { bail!("{}", l.trim()) }
                return Ok(());
            }
        }
    };
    say(b"")?;
    say(b"EHLO localhost\r\n")?;
    say(format!("MAIL FROM:<{from}>\r\n").as_bytes())?;
    for t in &to { say(format!("RCPT TO:<{t}>\r\n").as_bytes())? }
    say(b"DATA\r\n")?;
    say(&msg)?;
    let _ = say(b"QUIT\r\n");
    Ok(())
}

/// The message ready for DATA without its Bcc lines, the recipients and the sender it names.
fn prepare(raw: &[u8]) -> (Vec<u8>, Vec<String>, String) {
    let p = mail_parser::MessageParser::default().parse(raw);
    let mut to = vec![];
    if let Some(p) = &p {
        for a in [p.to(), p.cc(), p.bcc()].into_iter().flatten() { to.extend(a.iter().filter_map(|a| a.address().map(String::from))) }
    }
    let from = p.as_ref().and_then(|p| p.from()).and_then(|f| f.first()).and_then(|a| a.address()).map(String::from);
    let mut out = vec![];
    if from.is_none() { out.extend_from_slice(b"From: <noreply@localhost>\r\n") }
    let (mut head, mut skip) = (true, false);
    let lines: Vec<&[u8]> = raw.split(|b| *b == b'\n').collect();
    let n = if lines.last().map(|l| l.is_empty()).unwrap_or(false) { lines.len() - 1 } else { lines.len() };
    for l in &lines[..n] {
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        if head {
            if l.is_empty() { head = false } else if !l.starts_with(b" ") && !l.starts_with(b"\t") { skip = l.len() > 3 && l[..4].eq_ignore_ascii_case(b"bcc:") }
            if head && skip { continue }
        }
        if l.starts_with(b".") { out.push(b'.') }
        out.extend_from_slice(l);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b".\r\n");
    (out, to, from.unwrap_or("noreply@localhost".into()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn messages() {
        let (m, to, from) = super::prepare(b"To: Bob <bob@x.test>, amy@x.test\nBcc: spy@x.test,\n two@x.test\nSubject: Hi\n\n.dot\nBcc: body\n");
        let m = String::from_utf8(m).unwrap();
        assert_eq!(to, ["bob@x.test", "amy@x.test", "spy@x.test", "two@x.test"]);
        assert_eq!(from, "noreply@localhost");
        assert!(!m.contains("spy@") && !m.contains("two@") && m.contains("Subject: Hi\r\n\r\n..dot\r\nBcc: body\r\n.\r\n"), "{m}");
    }
}
