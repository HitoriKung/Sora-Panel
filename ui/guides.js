// Guides: step by step help for customers, in Thai and English, filled in with the values of this server.
import { state, h, t, icon, page, head, go } from "./core.js";

const th = () => window.Look.get().lang === "th";
/** The values of this server that the guides show. */
function values() {
  const s = state.me.server || {}, host = s.hostname || location.hostname;
  return { ip: s.ip || location.hostname, ns1: s.ns1 || "ns1." + host, ns2: s.ns2 || "ns2." + host, host, ftp: s.ftp_port || 21, passive: s.ftp_passive || "50000-50100",
    imap: s.imaps_port || 993, smtp: s.submission_port || 587, smtps: s.smtps_port || 465, pop: s.pop3s_port || 995, panel: location.origin, webmail: s.webmail ? `https://${host}:${s.webmail_port}` : "" };
}
/** `code`, **bold** and {value} in guide texts. */
function rich(text, v) {
  const out = [];
  String(text).replace(/\{(\w+)\}/g, (_, k) => v[k] ?? "").split(/(`[^`]+`|\*\*[^*]+\*\*|\[[^\]]+\]\([^)]+\))/).forEach((p) => {
    if (!p) return;
    if (p.startsWith("`")) out.push(h("code", null, p.slice(1, -1)));
    else if (p.startsWith("**")) out.push(h("b", null, p.slice(2, -2)));
    else if (p.startsWith("[")) { const [, l, u] = p.match(/\[([^\]]+)\]\(([^)]+)\)/); out.push(h("a", { href: u, target: u.startsWith("http") ? "_blank" : null, rel: "noopener" }, l)); }
    else out.push(p);
  });
  return out;
}

const GUIDES = {
  domain: {
    icon: "globe", hue: 255,
    en: { title: "Connect your domain", short: "Point a domain you bought elsewhere at this server.", time: "10 minutes, plus up to a day of waiting",
      parts: [
        { h: "Before you start", p: ["You need a domain from a domain company, such as GoDaddy, Namecheap, Hostinger, or a Thai registrar for .th names. Add it first under **Websites › Add website › New domain**. The panel then creates its folder and a DNS zone with all records."] },
        { h: "Choose one of two ways", table: [["", "Name servers (recommended)", "A record"], ["What you change", "The name servers of the domain", "One or two records at your current DNS"], ["Who keeps the DNS", "This server", "The company you use now"], ["Email, www, subdomains", "Set up by themselves", "You add each record by hand"], ["Good when", "The domain only serves this website", "You use Cloudflare or other services on the same domain"]] },
        { h: "Way 1: change the name servers", steps: ["Sign in at the company where you bought the domain.", "Open the domain and look for **Nameservers** or **DNS servers**. Choose **Custom nameservers**.", "Remove the old ones and enter `{ns1}` and `{ns2}`.", "Save. Everything else, including www, email and subdomains, now comes from this panel."], tip: "At some companies the name servers must be registered first. If the company refuses them, use way 2." },
        { h: "Way 2: add A records", steps: ["Open the DNS settings where the domain is managed now, such as your registrar or Cloudflare.", "Add or change a record of type **A** with name `@` (the domain itself) and value `{ip}`.", "Add a second **A** record with name `www` and the same value `{ip}`.", "Delete other A or AAAA records with the same names, or visitors may land somewhere else.", "For each subdomain you add in the panel, add an A record with its name, such as `shop`."] },
        { h: "Using Cloudflare", steps: ["Use way 2 and add the records in Cloudflare.", "Set the cloud to grey, **DNS only**, until HTTPS works here.", "Afterwards you may turn the proxy on again. Then choose **Full (strict)** under SSL/TLS in Cloudflare, never Flexible."], warn: "With the orange cloud on, Let's Encrypt often cannot reach this server and HTTPS fails." },
        { h: "Wait and check", steps: ["Changes take from a few minutes up to 24 hours, rarely 48, to reach every network.", "Check at [dnschecker.org](https://dnschecker.org): enter your domain, choose A, and look for `{ip}`.", "On a computer, run `nslookup yourdomain.com` and look for `{ip}`.", "When it shows up, open the website. Then turn on HTTPS under **Domain and HTTPS** of the website."] },
        { h: "Common problems", faq: [["The page says that no website is here", "The domain points here, but it is not added in the panel, or it was added with a different spelling. Add it under Websites."], ["The old website still shows", "Your computer or network remembers the old address. Wait, or try another network such as mobile data."], ["HTTPS cannot be issued", "Both the domain and www must point to {ip} and the Cloudflare proxy must be off. Wait until dnschecker shows the new address everywhere."]] },
      ] },
    th: { title: "เชื่อมโดเมนเข้ากับโฮสติ้ง", short: "ชี้โดเมนที่ซื้อจากที่อื่นมายังเซิร์ฟเวอร์นี้", time: "ทำ 10 นาที และรอระบบอัปเดตไม่เกิน 1 วัน",
      parts: [
        { h: "ก่อนเริ่ม", p: ["ต้องมีโดเมนที่ซื้อจากผู้ให้บริการโดเมน เช่น GoDaddy, Namecheap, Hostinger หรือผู้ให้บริการไทยสำหรับ .th แล้วเพิ่มโดเมนในแผงควบคุมก่อนที่ **เว็บไซต์ › เพิ่มเว็บไซต์ › โดเมนใหม่** ระบบจะสร้างโฟลเดอร์และโซน DNS พร้อมระเบียนทั้งหมดให้อัตโนมัติ"] },
        { h: "เลือกวิธีใดวิธีหนึ่ง", table: [["", "เปลี่ยน Name Server (แนะนำ)", "ใช้ A Record"], ["สิ่งที่ต้องแก้", "Name Server ของโดเมน", "ระเบียน 1–2 รายการที่ DNS เดิม"], ["ใครดูแล DNS", "เซิร์ฟเวอร์นี้", "ผู้ให้บริการที่ใช้อยู่ตอนนี้"], ["อีเมล, www, ซับโดเมน", "ตั้งค่าให้เองทั้งหมด", "ต้องเพิ่มเองทีละรายการ"], ["เหมาะกับ", "โดเมนที่ใช้กับเว็บนี้อย่างเดียว", "ใช้ Cloudflare หรือบริการอื่นร่วมกับโดเมนเดียวกัน"]] },
        { h: "วิธีที่ 1: เปลี่ยน Name Server", steps: ["เข้าสู่ระบบที่เว็บไซต์ของบริษัทที่ซื้อโดเมนมา", "เปิดหน้าโดเมน แล้วหาเมนู **Nameservers** หรือ **DNS Servers** เลือก **Custom nameservers**", "ลบค่าเดิมออก แล้วใส่ `{ns1}` และ `{ns2}`", "กดบันทึก จากนั้น www อีเมล และซับโดเมนทั้งหมดจะใช้ค่าจากแผงควบคุมนี้เอง"], tip: "บางบริษัทต้องจดทะเบียน Name Server ก่อนจึงจะใช้ได้ ถ้าระบบไม่ยอมรับ ให้ใช้วิธีที่ 2 แทน" },
        { h: "วิธีที่ 2: เพิ่ม A Record", steps: ["เปิดหน้าตั้งค่า DNS ของที่ที่ดูแลโดเมนอยู่ตอนนี้ เช่น บริษัทที่ซื้อโดเมน หรือ Cloudflare", "เพิ่มหรือแก้ระเบียนชนิด **A** ชื่อ `@` (คือตัวโดเมนเอง) ค่าเป็น `{ip}`", "เพิ่มระเบียน **A** อีกรายการ ชื่อ `www` ค่าเดียวกันคือ `{ip}`", "ลบระเบียน A หรือ AAAA อื่นที่ใช้ชื่อเดียวกันออก ไม่อย่างนั้นผู้เข้าชมอาจไปเจอเว็บอื่น", "ถ้าเพิ่มซับโดเมนในแผงควบคุม ให้เพิ่ม A Record ตามชื่อซับโดเมนนั้นด้วย เช่น `shop`"] },
        { h: "ถ้าใช้ Cloudflare", steps: ["ใช้วิธีที่ 2 และเพิ่มระเบียนใน Cloudflare", "ตั้งรูปเมฆเป็นสีเทา (**DNS only**) จนกว่า HTTPS ที่นี่จะใช้งานได้", "หลังจากนั้นจะเปิดเมฆสีส้มอีกครั้งก็ได้ แต่ให้ตั้ง SSL/TLS ใน Cloudflare เป็น **Full (strict)** ห้ามใช้ Flexible"], warn: "ถ้าเปิดเมฆสีส้มไว้ Let's Encrypt มักเข้าถึงเซิร์ฟเวอร์นี้ไม่ได้ ทำให้ขอ HTTPS ไม่สำเร็จ" },
        { h: "รอและตรวจสอบ", steps: ["การเปลี่ยนแปลงใช้เวลาตั้งแต่ไม่กี่นาทีถึง 24 ชั่วโมง (นานสุดประมาณ 48 ชั่วโมง)", "ตรวจได้ที่ [dnschecker.org](https://dnschecker.org) ใส่ชื่อโดเมน เลือกชนิด A แล้วดูว่าขึ้น `{ip}` หรือยัง", "หรือบนคอมพิวเตอร์ พิมพ์คำสั่ง `nslookup yourdomain.com` แล้วดูว่าได้ `{ip}`", "เมื่อขึ้นแล้ว ลองเปิดเว็บไซต์ จากนั้นเปิด HTTPS ที่เมนู **โดเมนและ HTTPS** ของเว็บไซต์"] },
        { h: "ปัญหาที่พบบ่อย", faq: [["หน้าเว็บขึ้นว่ายังไม่มีเว็บไซต์ที่นี่", "โดเมนชี้มาถูกแล้ว แต่ยังไม่ได้เพิ่มในแผงควบคุม หรือสะกดชื่อไม่ตรงกัน ให้เพิ่มที่เมนูเว็บไซต์"], ["ยังเห็นเว็บเก่าอยู่", "เครื่องหรือเครือข่ายยังจำที่อยู่เดิมไว้ รอสักพัก หรือลองเปิดด้วยเครือข่ายอื่น เช่น เน็ตมือถือ"], ["ขอ HTTPS ไม่ผ่าน", "ทั้งโดเมนและ www ต้องชี้มาที่ {ip} และต้องปิดเมฆสีส้มของ Cloudflare รอจน dnschecker แสดงที่อยู่ใหม่ครบทุกที่"]] },
      ] },
  },
  upload: {
    icon: "up", hue: 75,
    en: { title: "Upload your website", short: "Put your files online with the file manager.", time: "5 minutes",
      parts: [
        { h: "Where the files go", p: ["Every website has its own folder. For example.com it is `domains/example.com/public_html`. Whatever is in that folder is what visitors see. The first page must be called `index.php` or `index.html`."] },
        { h: "Upload with the file manager", steps: ["Open **Files**, or the **Files** button on the page of the website.", "Open the folder `domains/yourdomain/public_html`.", "Drag files and folders from your computer into the window, or press **Upload**.", "Wait until the progress reaches 100%, then open your website."] },
        { h: "Many files? Upload one ZIP", steps: ["On your computer, put everything into one ZIP file. Zip the contents, not the folder around them.", "Upload the ZIP into `public_html`.", "Right-click it and choose **Extract here**.", "Delete the ZIP afterwards."], tip: "One ZIP uploads much faster and safer than thousands of small files." },
        { h: "Check", steps: ["`index.php` or `index.html` must be directly inside `public_html`, not inside another folder.", "If the website shows a list of files or a 403 page, the index file is missing or in the wrong folder.", "Names are case sensitive: `Logo.png` and `logo.png` are two different files."] },
        { h: "Websites with a database", steps: ["Create a database and a user under **Databases**.", "Import your .sql file with phpMyAdmin or the import of the panel.", "Put the database name, user, password and server `localhost` into the configuration of your website."] },
      ] },
    th: { title: "อัปโหลดไฟล์เว็บไซต์", short: "นำไฟล์ขึ้นเว็บด้วยตัวจัดการไฟล์", time: "5 นาที",
      parts: [
        { h: "ไฟล์ต้องอยู่ที่ไหน", p: ["ทุกเว็บไซต์มีโฟลเดอร์ของตัวเอง เช่น example.com จะอยู่ที่ `domains/example.com/public_html` ไฟล์ในโฟลเดอร์นี้คือสิ่งที่ผู้เข้าชมเห็น และหน้าแรกต้องชื่อ `index.php` หรือ `index.html`"] },
        { h: "อัปโหลดด้วยตัวจัดการไฟล์", steps: ["เปิดเมนู **ไฟล์** หรือกดปุ่ม **ไฟล์** ในหน้าของเว็บไซต์", "เข้าโฟลเดอร์ `domains/ชื่อโดเมน/public_html`", "ลากไฟล์และโฟลเดอร์จากคอมพิวเตอร์มาวางในหน้าต่าง หรือกดปุ่ม **อัปโหลด**", "รอจนแถบความคืบหน้าถึง 100% แล้วลองเปิดเว็บไซต์"] },
        { h: "ไฟล์เยอะ? อัปโหลดเป็น ZIP ไฟล์เดียว", steps: ["บีบอัดไฟล์ทั้งหมดเป็น ZIP ไฟล์เดียวบนคอมพิวเตอร์ (บีบอัดตัวไฟล์ข้างใน ไม่ใช่โฟลเดอร์ที่ครอบอยู่)", "อัปโหลดไฟล์ ZIP เข้า `public_html`", "คลิกขวาที่ไฟล์ แล้วเลือก **แตกไฟล์ที่นี่**", "ลบไฟล์ ZIP ทิ้งเมื่อเสร็จแล้ว"], tip: "อัปโหลด ZIP ไฟล์เดียวเร็วและปลอดภัยกว่าอัปโหลดไฟล์เล็กๆ หลายพันไฟล์มาก" },
        { h: "ตรวจสอบ", steps: ["`index.php` หรือ `index.html` ต้องอยู่ใน `public_html` โดยตรง ไม่ได้อยู่ในโฟลเดอร์ย่อยอีกชั้น", "ถ้าเว็บแสดงรายชื่อไฟล์หรือหน้า 403 แปลว่าไม่มีไฟล์หน้าแรก หรือวางผิดโฟลเดอร์", "ชื่อไฟล์ตัวพิมพ์เล็กและใหญ่ไม่เหมือนกัน `Logo.png` กับ `logo.png` คือคนละไฟล์"] },
        { h: "เว็บไซต์ที่ใช้ฐานข้อมูล", steps: ["สร้างฐานข้อมูลและผู้ใช้ที่เมนู **ฐานข้อมูล**", "นำเข้าไฟล์ .sql ผ่าน phpMyAdmin หรือเมนูนำเข้าของแผงควบคุม", "ใส่ชื่อฐานข้อมูล ผู้ใช้ รหัสผ่าน และเซิร์ฟเวอร์ `localhost` ในไฟล์ตั้งค่าของเว็บไซต์"] },
      ] },
  },
  ftp: {
    icon: "ftp", hue: 130,
    en: { title: "Connect with FTP", short: "Use FileZilla to work with your files from your computer.", time: "10 minutes",
      parts: [
        { h: "What you need", p: ["An FTP program. We recommend **FileZilla Client**, free for Windows, macOS and Linux, from [filezilla-project.org](https://filezilla-project.org). Take the Client, not the Server, and skip extra offers in the installer."] },
        { h: "1. Create an FTP account", steps: ["Open **FTP accounts** and press **Create FTP account**.", "Choose a username and a strong password, and the folder it may open, such as `domains/example.com/public_html`.", "Save. The full username is shown in the list, use it exactly like that."] },
        { h: "2. Enter it in FileZilla", steps: ["Open FileZilla and choose **File › Site Manager › New site**.", "Protocol: **FTP - File Transfer Protocol**.", "Host: `{host}`, Port: `{ftp}`.", "Encryption: **Use explicit FTP over TLS if available**.", "Logon Type: **Normal**, then your username and password.", "Open the **Transfer Settings** tab and choose **Passive**. Press **Connect**."], tip: "The first time, FileZilla shows the certificate of the server. Tick Always trust and press OK." },
        { h: "3. Move files", steps: ["Left is your computer, right is the server.", "Drag files from left to right to upload, and from right to left to download.", "The queue at the bottom shows progress and failed transfers. Right-click failed ones to try again."] },
        { h: "Settings at a glance", table: [["Setting", "Value"], ["Host", "{host}"], ["Port", "{ftp}"], ["Encryption", "Explicit FTP over TLS"], ["Transfer mode", "Passive"], ["Passive ports", "{passive}"]] },
        { h: "Common problems", faq: [["Connection timed out or stops at directory listing", "Choose Passive mode. A firewall at your network may block the passive ports {passive}."], ["Login incorrect", "Use the full username from the list of FTP accounts. Passwords are case sensitive."], ["Too many connections", "Under Edit › Settings › Transfers set Maximum simultaneous transfers to 2."], ["Files upload but the website does not change", "You may be in the wrong folder, or your browser shows a copy it saved. Press Ctrl+F5."]] },
      ] },
    th: { title: "เชื่อมต่อด้วย FTP", short: "ใช้ FileZilla จัดการไฟล์จากคอมพิวเตอร์ของคุณ", time: "10 นาที",
      parts: [
        { h: "สิ่งที่ต้องมี", p: ["โปรแกรม FTP เราแนะนำ **FileZilla Client** ใช้ฟรีทั้ง Windows, macOS และ Linux ดาวน์โหลดที่ [filezilla-project.org](https://filezilla-project.org) เลือกตัว Client (ไม่ใช่ Server) และระหว่างติดตั้งให้ข้ามโปรแกรมเสริมที่เสนอมา"] },
        { h: "1. สร้างบัญชี FTP", steps: ["เปิดเมนู **บัญชี FTP** แล้วกด **สร้างบัญชี FTP**", "ตั้งชื่อผู้ใช้ รหัสผ่านที่ปลอดภัย และโฟลเดอร์ที่ให้เข้าถึง เช่น `domains/example.com/public_html`", "บันทึก ชื่อผู้ใช้แบบเต็มจะแสดงในรายการ ให้ใช้ตามนั้นทุกตัวอักษร"] },
        { h: "2. ตั้งค่าใน FileZilla", steps: ["เปิด FileZilla แล้วไปที่ **File › Site Manager › New site**", "Protocol: **FTP - File Transfer Protocol**", "Host: `{host}` และ Port: `{ftp}`", "Encryption: **Use explicit FTP over TLS if available**", "Logon Type: **Normal** แล้วใส่ชื่อผู้ใช้และรหัสผ่าน", "ไปที่แท็บ **Transfer Settings** เลือก **Passive** แล้วกด **Connect**"], tip: "ครั้งแรก FileZilla จะแสดงใบรับรองของเซิร์ฟเวอร์ ให้ติ๊ก Always trust แล้วกด OK" },
        { h: "3. ย้ายไฟล์", steps: ["ฝั่งซ้ายคือคอมพิวเตอร์ของคุณ ฝั่งขวาคือเซิร์ฟเวอร์", "ลากไฟล์จากซ้ายไปขวาเพื่ออัปโหลด และจากขวาไปซ้ายเพื่อดาวน์โหลด", "คิวด้านล่างแสดงความคืบหน้าและไฟล์ที่ล้มเหลว คลิกขวาที่ไฟล์ที่ล้มเหลวเพื่อลองใหม่"] },
        { h: "สรุปค่าที่ใช้", table: [["การตั้งค่า", "ค่า"], ["Host", "{host}"], ["Port", "{ftp}"], ["Encryption", "Explicit FTP over TLS"], ["Transfer mode", "Passive"], ["Passive ports", "{passive}"]] },
        { h: "ปัญหาที่พบบ่อย", faq: [["เชื่อมต่อหมดเวลา หรือค้างตอนแสดงรายการไฟล์", "เลือกโหมด Passive และไฟร์วอลล์ของเครือข่ายคุณอาจบล็อกพอร์ต {passive}"], ["Login incorrect", "ใช้ชื่อผู้ใช้แบบเต็มจากรายการบัญชี FTP และรหัสผ่านต้องตรงตัวพิมพ์เล็กใหญ่"], ["Too many connections", "ไปที่ Edit › Settings › Transfers ตั้ง Maximum simultaneous transfers เป็น 2"], ["อัปโหลดแล้วแต่เว็บไม่เปลี่ยน", "อาจอัปโหลดผิดโฟลเดอร์ หรือเบราว์เซอร์แสดงหน้าที่จำไว้ ลองกด Ctrl+F5"]] },
      ] },
  },
  https: {
    icon: "lock", hue: 145,
    en: { title: "Turn on HTTPS", short: "A free certificate, renewed by itself.", time: "2 minutes",
      parts: [
        { h: "What you need", steps: ["The domain and www point to `{ip}`. See [Connect your domain](#/guide/domain).", "If you use Cloudflare, the cloud is grey (DNS only) for now."] },
        { h: "Get the certificate", steps: ["Open the website and choose **Domain and HTTPS**.", "Press **Get from Let's Encrypt** and wait about a minute.", "Tick **Always use HTTPS**, so visitors on http:// move to https:// by themselves."], tip: "The certificate renews by itself before it runs out. You do not need to do anything." },
        { h: "If it fails", faq: [["Domain does not point here", "Wait until dnschecker.org shows {ip} for the domain and www."], ["Too many requests", "Let's Encrypt allows a limited number of tries per week. Wait an hour and try again."], ["Mixed content warnings", "Your pages load pictures or scripts with http://. Change those links to https:// or to paths starting with /."]] },
      ] },
    th: { title: "เปิดใช้ HTTPS", short: "ใบรับรองฟรีที่ต่ออายุให้เอง", time: "2 นาที",
      parts: [
        { h: "สิ่งที่ต้องมี", steps: ["โดเมนและ www ชี้มาที่ `{ip}` แล้ว ดู [เชื่อมโดเมนเข้ากับโฮสติ้ง](#/guide/domain)", "ถ้าใช้ Cloudflare ให้ตั้งเมฆเป็นสีเทา (DNS only) ไว้ก่อน"] },
        { h: "ขอใบรับรอง", steps: ["เปิดเว็บไซต์ แล้วเลือกเมนู **โดเมนและ HTTPS**", "กด **ขอจาก Let's Encrypt** แล้วรอประมาณ 1 นาที", "ติ๊ก **ใช้ HTTPS เสมอ** เพื่อให้ผู้เข้าชมที่เข้าทาง http:// ถูกพาไป https:// อัตโนมัติ"], tip: "ใบรับรองต่ออายุเองก่อนหมดอายุ ไม่ต้องทำอะไรเพิ่ม" },
        { h: "ถ้าขอไม่สำเร็จ", faq: [["โดเมนยังไม่ได้ชี้มาที่นี่", "รอจน dnschecker.org แสดง {ip} ทั้งโดเมนและ www"], ["Too many requests", "Let's Encrypt จำกัดจำนวนครั้งต่อสัปดาห์ รอสักชั่วโมงแล้วลองใหม่"], ["เตือนเรื่อง Mixed content", "หน้าเว็บยังโหลดรูปหรือสคริปต์ผ่าน http:// ให้เปลี่ยนเป็น https:// หรือใช้ที่อยู่ที่ขึ้นต้นด้วย /"]] },
      ] },
  },
  email: {
    icon: "mail", hue: 235,
    en: { title: "Set up email", short: "Mailboxes on your domain in Outlook, Gmail or your phone.", time: "10 minutes",
      parts: [
        { h: "1. Create a mailbox", steps: ["Open **Email** and press **Create mailbox**, for example info@yourdomain.", "Choose a strong password and the size of the mailbox."] },
        { h: "2. Read mail in the browser", p: ["{webmailText}"] },
        { h: "3. Add it to a mail program", table: [["Setting", "Value"], ["Username", "The whole address, such as info@yourdomain"], ["Incoming (IMAP)", "{host}, port {imap}, SSL/TLS"], ["Outgoing (SMTP)", "{host}, port {smtp}, STARTTLS (or {smtps} with SSL/TLS)"], ["Outgoing needs sign in", "Yes, the same username and password"]] },
        { h: "So that mail does not land in spam", steps: ["Keep the MX, SPF, DKIM and DMARC records that the panel created. With way 2 of the domain guide, copy them from **DNS** to your DNS provider.", "Press **Check mail records** on the Email page to see that every record is in place.", "Do not send bulk mail to people who did not ask for it."] },
      ] },
    th: { title: "ตั้งค่าอีเมล", short: "ใช้อีเมลโดเมนของคุณใน Outlook, Gmail หรือมือถือ", time: "10 นาที",
      parts: [
        { h: "1. สร้างกล่องอีเมล", steps: ["เปิดเมนู **อีเมล** แล้วกด **สร้างกล่องจดหมาย** เช่น info@ชื่อโดเมน", "ตั้งรหัสผ่านที่ปลอดภัยและขนาดกล่องอีเมล"] },
        { h: "2. อ่านอีเมลผ่านเบราว์เซอร์", p: ["{webmailText}"] },
        { h: "3. เพิ่มในโปรแกรมอีเมล", table: [["การตั้งค่า", "ค่า"], ["ชื่อผู้ใช้", "อีเมลแบบเต็ม เช่น info@ชื่อโดเมน"], ["ขาเข้า (IMAP)", "{host} พอร์ต {imap} แบบ SSL/TLS"], ["ขาออก (SMTP)", "{host} พอร์ต {smtp} แบบ STARTTLS (หรือ {smtps} แบบ SSL/TLS)"], ["ขาออกต้องเข้าสู่ระบบ", "ใช่ ใช้ชื่อผู้ใช้และรหัสผ่านเดียวกัน"]] },
        { h: "ไม่ให้อีเมลตกไปอยู่ในสแปม", steps: ["อย่าลบระเบียน MX, SPF, DKIM และ DMARC ที่แผงควบคุมสร้างไว้ ถ้าใช้วิธี A Record ให้คัดลอกระเบียนเหล่านี้จากเมนู **DNS** ไปใส่ที่ผู้ให้บริการ DNS ด้วย", "กดปุ่ม **ตรวจเรคคอร์ดอีเมล** ในหน้าอีเมล เพื่อดูว่าระเบียนครบทุกรายการ", "อย่าส่งอีเมลจำนวนมากถึงคนที่ไม่ได้ขอรับ"] },
      ] },
  },
  database: {
    icon: "db", hue: 160,
    en: { title: "Databases and phpMyAdmin", short: "Create a MySQL database and connect your website.", time: "5 minutes",
      parts: [
        { h: "Create a database", steps: ["Open **Databases** and press **Create database**.", "Give it a name and a user with a strong password.", "Note the full names shown in the list. They start with your account name."] },
        { h: "Connect your website", table: [["Setting", "Value"], ["Server or host", "localhost"], ["Port", "3306"], ["Database", "The full name from the list"], ["User and password", "The ones you just chose"]] },
        { h: "Import or manage data", steps: ["Press **phpMyAdmin** next to the database to open it, already signed in.", "Choose **Import** to load a .sql file, or **Export** to save one.", "For files larger than the upload limit, use the import of the panel under Databases."] },
      ] },
    th: { title: "ฐานข้อมูลและ phpMyAdmin", short: "สร้างฐานข้อมูล MySQL และเชื่อมกับเว็บไซต์", time: "5 นาที",
      parts: [
        { h: "สร้างฐานข้อมูล", steps: ["เปิดเมนู **ฐานข้อมูล** แล้วกด **สร้างฐานข้อมูล**", "ตั้งชื่อ และสร้างผู้ใช้พร้อมรหัสผ่านที่ปลอดภัย", "จดชื่อแบบเต็มที่แสดงในรายการไว้ ชื่อจะขึ้นต้นด้วยชื่อบัญชีของคุณ"] },
        { h: "เชื่อมกับเว็บไซต์", table: [["การตั้งค่า", "ค่า"], ["Server หรือ Host", "localhost"], ["Port", "3306"], ["ชื่อฐานข้อมูล", "ชื่อเต็มจากรายการ"], ["ผู้ใช้และรหัสผ่าน", "ที่เพิ่งตั้งไว้"]] },
        { h: "นำเข้าหรือจัดการข้อมูล", steps: ["กดปุ่ม **phpMyAdmin** ข้างฐานข้อมูล ระบบจะพาเข้าไปโดยไม่ต้องใส่รหัสอีก", "เลือก **Import** เพื่อนำเข้าไฟล์ .sql หรือ **Export** เพื่อบันทึกออกมา", "ถ้าไฟล์ใหญ่เกินกว่าที่อัปโหลดได้ ให้ใช้เมนูนำเข้าของแผงควบคุมในหน้าฐานข้อมูล"] },
      ] },
  },
};
const ORDER = ["domain", "upload", "ftp", "https", "email", "database"];

function part(p, v) {
  const r = (x) => rich(x, v);
  return h("section", { class: "gpart" }, h("h2", null, r(p.h)),
    p.p && p.p.map((x) => h("p", null, r(x))),
    p.steps && h("ol", { class: "gsteps" }, p.steps.map((x) => h("li", null, r(x)))),
    p.table && h("div", { class: "gtable" }, h("table", null, h("thead", null, h("tr", null, p.table[0].map((c) => h("th", null, r(c))))), h("tbody", null, p.table.slice(1).map((row) => h("tr", null, row.map((c, i) => (i ? h("td", null, r(c)) : h("th", { scope: "row" }, r(c))))))))),
    p.faq && h("div", { class: "gfaq" }, p.faq.map(([q, a]) => h("details", null, h("summary", null, r(q)), h("p", null, r(a))))),
    p.tip && h("div", { class: "note gtip" }, icon("spark"), h("span", null, r(p.tip))),
    p.warn && h("div", { class: "note warn gtip" }, icon("warn"), h("span", null, r(p.warn))));
}
page("guide", async (which) => {
  const lang = th() ? "th" : "en", v = values();
  v.webmailText = v.webmail ? (lang === "th" ? `เปิด [Webmail](${v.webmail}) แล้วเข้าสู่ระบบด้วยอีเมลแบบเต็มและรหัสผ่าน` : `Open [Webmail](${v.webmail}) and sign in with the whole address and the password.`)
    : lang === "th" ? "ถ้าผู้ให้บริการติดตั้ง Roundcube ไว้ กล่องจดหมายแต่ละกล่องในหน้าอีเมลจะมีปุ่มเปิดอ่าน" : "If your provider installed Roundcube, every mailbox on the Email page has a button that opens it.";
  const g = GUIDES[which];
  if (!g) return [head("Guides", "Step by step help with the values of this server already filled in."),
    h("div", { class: "guides" }, ORDER.map((k) => { const x = GUIDES[k], c = x[lang]; return h("a", { class: "guide", href: `#/guide/${k}`, style: `--hue:${x.hue}` }, h("span", { class: "q" }, icon(x.icon)), h("b", null, c.title), h("span", { class: "muted" }, c.short), h("small", { class: "muted" }, icon("clock"), c.time)); }))];
  const c = g[lang], i = ORDER.indexOf(which), next = ORDER[i + 1];
  return [h("a", { class: "back", href: "#/guide" }, icon("back"), t("Guides")),
    h("div", { class: "gwrap" },
      h("article", { class: "gdoc panel" },
        h("header", { class: "ghead", style: `--hue:${g.hue}` }, h("span", { class: "q" }, icon(g.icon)), h("div", null, h("h1", null, c.title), h("p", { class: "muted" }, c.short, " · ", c.time))),
        h("div", { class: "body" }, c.parts.map((p) => part(p, v))),
        next && h("footer", null, h("a", { class: "btn main", href: `#/guide/${next}` }, t("Next guide"), ": ", GUIDES[next][lang].title, icon("right")))),
      h("nav", { class: "gtoc panel", "aria-label": t("Guides") }, h("b", null, t("Guides")), ORDER.map((k) => h("a", { href: `#/guide/${k}`, "aria-current": k === which ? "page" : null }, icon(GUIDES[k].icon), GUIDES[k][lang].title))))];
});
