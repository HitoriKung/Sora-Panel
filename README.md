# SORA PANEL

A web hosting control panel for Linux (Debian 13, Ubuntu 24.04) and Windows (10, 11, Server 2022), written in Rust. One program contains the panel, the web server, FTP, DNS, mail and the task scheduler. PHP, MariaDB and phpMyAdmin are separate programs that the panel downloads and runs for you.

**[ภาษาไทย](README.th.md)**

## Install on a Linux server

### 1. What you need

| | |
|---|---|
| System | Debian 13 or Ubuntu 24.04, 64-bit Intel or AMD (x86_64), with systemd |
| Server | A new, empty one. Apache, nginx, MySQL or another panel would use the same ports |
| Memory | 1 GB to run it, 2 GB or more for several websites. Building it yourself wants about 2 GB, with swap if the server is smaller |
| Disk | 10 GB or more. Building needs about 3 GB of that for a while |
| Access | `root`, or a user with `sudo` |
| Domain | Optional at first. HTTPS without a warning, mail and AI connections need one |

### 2. Open the ports

The panel does not touch your firewall. Allow these there, and in the firewall of your hosting provider if it has one:

| Port | For |
|---|---|
| 80, 443 (TCP) | Websites, and Let's Encrypt |
| 8880 (TCP) | The panel |
| 8881, 8882 (TCP) | phpMyAdmin, Roundcube |
| 21, 50000-50100 (TCP) | FTP |
| 53 (TCP and UDP) | DNS, only if this server answers for your domains |
| 25, 465, 587 (TCP) | Mail in and out |
| 143, 993, 110, 995 (TCP) | Mail programs |

With `ufw`, for the panel and websites alone (keep 22, or you lock yourself out):

```sh
ufw allow 22/tcp
ufw allow 80/tcp
ufw allow 443/tcp
ufw allow 8880/tcp
ufw enable
```

### 3. Build and install

Sign in as root (`sudo -i`), then install the tools:

```sh
apt update
apt install -y build-essential git curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
```

Fetch the source and install it. The first build takes several minutes.

```sh
git clone https://github.com/HitoriKung/Sora-Panel.git /opt/sorapanel-src
cd /opt/sorapanel-src
sh install.sh
```

Use `sh install.sh --local` if only the server itself may reach the panel. You then open it through a tunnel: `ssh -L 8880:127.0.0.1:8880 root@SERVER` and `http://localhost:8880`.

If you were given a finished package instead of the source, no build is needed:

```sh
tar xzf sorapanel-linux-x86_64.tar.gz
cd sorapanel
sh install.sh
```

### 4. First visit

1. The installer ends with an address such as `https://203.0.113.5:8880` and a **setup code**. Open the address. The browser warns about the certificate, because the server has no name yet; that is expected.
2. Choose the language and look, enter the setup code, and create the administrator. Write the password down.
3. Leave the host name empty, or enter one that points to the server, such as `server.example.com`.
4. Choose what to install. For most servers: the recommended PHP version, MariaDB and phpMyAdmin. Wait until everything is ready.

The code is also in `/var/lib/sorapanel/setup-code.txt`.

### 5. A name and HTTPS for the panel

1. At your domain provider, add an **A record** such as `panel.example.com` that points to the server's IP address.
2. In the panel open **Branding**, enter it under **Own address of the panel** and save.
3. Press **Get from Let's Encrypt**. Port 80 has to be open for this.
4. From then on use `https://panel.example.com`.

### 6. The first website

1. Open **Websites** and add your domain.
2. Point the domain to the server with an A record. The panel shows the address and the steps.
3. Get the certificate on the page of the website.
4. Upload files, or install WordPress or Laravel from the website's page, or let an AI do it (see [Build websites with an AI](#build-websites-with-an-ai)).

### 7. Mail

Sending directly needs outgoing port 25, which many providers close at first. Ask them to open it, and set the **reverse DNS** of the IP address to the host name of the server. **Server > Mail server** checks both. Otherwise enter an SMTP service there.

### Daily use

```sh
systemctl status sorapanel            # is it running?
systemctl restart sorapanel           # restart
journalctl -u sorapanel -n 50         # latest messages
```

- Settings are in `/etc/sorapanel/config.toml`, all data in `/var/lib/sorapanel`, the program is `/usr/local/bin/sorapanel`.
- **Every account has a Linux user of its own**, so PHP, applications and tasks of one customer cannot read the files of another, nor those of the panel.
- PHP comes from the packages of Ondřej Surý (deb.sury.org, on Ubuntu ppa:ondrej/php) and MariaDB from the system. Run `apt update && apt upgrade` regularly: that also updates them. Press **Update** next to MariaDB afterwards, or restart the panel, so that the new version is used.
- Files that you put into a home as root stay yours, and the customer cannot change them. Give them away with `chown -R --reference=/var/lib/sorapanel/homes/NAME /var/lib/sorapanel/homes/NAME`.

### Update

Make a copy first, then build and install over it. Settings and data stay.

```sh
systemctl stop sorapanel
cp -a /usr/local/bin/sorapanel /var/lib/sorapanel/panel.db* /var/lib/sorapanel/secret.key /root/
cd /opt/sorapanel-src
git pull
sh install.sh
```

`install.sh` starts the panel again at the end. The websites are down while it builds; to avoid that, run `git pull` and `cargo build --release` before stopping the panel.

### Lost password or phone

This prints a new password, turns two-step sign in off and removes the networks and other limits set for this account. Add the username if it is not `admin`.

```sh
sorapanel reset-admin --config /etc/sorapanel/config.toml
sorapanel reset-admin USERNAME --config /etc/sorapanel/config.toml
```

### Remove

```sh
sorapanel service uninstall
```

Accounts, websites and settings stay in `/var/lib/sorapanel` and `/etc/sorapanel` until you delete them yourself.

### If something does not work

| What you see | What to do |
|---|---|
| The address does not open | `systemctl status sorapanel`, then check port 8880 in both firewalls |
| "The panel did not stay up" | `journalctl -u sorapanel -n 30` shows the reason |
| A service shows an error under **Services** | Another program uses its port. `ss -ltnp` shows which |
| No certificate from Let's Encrypt | The name must point to this server, and port 80 must be open |
| The build is killed | Too little memory. Add swap: `fallocate -l 2G /swapfile && chmod 600 /swapfile && mkswap /swapfile && swapon /swapfile` |
| `cargo` is not found | `. "$HOME/.cargo/env"`, as the same user that installed Rust |
| A website does not work | **Check and repair** on its page finds the cause |

## Build websites with an AI

Open **MCP** in the panel, copy the address (`https://panel.example.com/mcp`) and add it as a connector in Claude, ChatGPT, Claude Code, Cursor or VS Code. Sign in and choose **Look and change**. Then simply ask:

- "Create a blog with Laravel on blog.example.com, with a database."
- "Install WordPress on shop.example.com in Thai with a contact page."
- "Put https://github.com/name/project on app.example.com."

| | Tools |
|---|---|
| Guide | `how_to_build` gives the AI the steps for Laravel, WordPress, PHP, applications, Discord bots or GitHub. `how_it_works` explains every part of the panel |
| Laravel | `install_laravel`, `prepare_laravel`, `connect_laravel_database`, `laravel_scheduler`, `laravel_status` |
| WordPress | `install_wordpress`, `wordpress_status`, and WP-CLI with `run_command` |
| Commands | `run_command` (artisan, Composer, WP-CLI, npm, node, python and others), `command_status`, `stop_command` |
| Applications | `create_application`, `setup_application`, `change_application`, `connect_application`, `set_application_variables`, `control_application` |
| Discord | `discord_bot_status`, `design_discord_bot`. The token is always entered by you in the panel |
| Malware | `scan_files`, `security_report`, `preview_cleaning`, `clean_file`, `quarantine_file`, `security_incidents` |
| GitHub | `connect_github`, `update_from_github`, `github_status` |

Also files, databases, DNS, HTTPS certificates, redirects, protected folders, FTP accounts, scheduled tasks, backups and mail. Commands run as the Linux user of the account with the limits of its plan, without a shell, one at a time, for at most 30 minutes. They need a plan that allows running programs. Composer and WP-CLI are fetched from their makers when they are first used and checked against the published checksums. The options of a command are not written to the activity log, because they may hold passwords.

## Windows

The Windows version is no longer developed. It is kept as it is; use Linux for anything new.

Double-click `start.bat`, or run it in a terminal:

```powershell
.\start.bat
```

1. Open http://localhost:8880
2. The first time, an installer opens. Choose the language and look, the administrator's name and password, and the programs to install (PHP, MariaDB, phpMyAdmin). It shows the progress until everything is ready. This needs the internet. From another computer it also asks for the code in `data\setup-code.txt`.
3. Open **Websites** and add one. A name that ends in `.localhost`, such as `test.localhost`, works on this PC without any DNS setup.

PHP and MariaDB need the [Microsoft Visual C++ Redistributable (x64)](https://aka.ms/vs/17/release/vc_redist.x64.exe). Windows Server often does not have it; the panel warns you when it is missing.

## Start with Windows

Close the panel, then right-click `install-service.bat` and choose **Run as administrator**. SORA PANEL then runs as a Windows service: it starts with the computer, before anyone signs in, and starts again after a failure. It uses its own account, `NT SERVICE\SoraPanel`, without administrator rights. The same folder and data are used, so nothing has to be moved. Scheduled tasks and applications then run as that account too, so install Node.js or Python for all users.

`uninstall-service.bat` removes the service and keeps your data. To update the program, run these as administrator:

```powershell
.\target\release\sorapanel.exe service stop
cargo build --release
.\target\release\sorapanel.exe service start
```

## Build on Windows

To build it yourself you need Rust and the Visual Studio workload "Desktop development with C++". Use PowerShell or cmd, not Git Bash, which has its own `link.exe`.

```powershell
cargo build --release
```

## Roles

| | Administrator | Reseller | Customer |
|---|---|---|---|
| Own websites, files, databases, mail, DNS, FTP, tasks, backups | yes | yes | yes |
| Create customers and plans, log in as a customer | everyone | own customers | no |
| Own name, logo, colour and address for the panel | yes | yes | no |
| Allow or block the API for an account | everyone | own customers | no |
| Announcements, resource use and the look new accounts begin with | everyone | own customers | no |
| Create resellers | yes | no | no |
| Services, PHP versions, Google Drive, protection, activity log, settings | yes | no | no |

A plan limits disk, traffic, domains, databases, mailboxes, processor and memory. A reseller's plan is shared by all of that reseller's customers. Processor and memory limits cover PHP, applications and scheduled tasks, not MariaDB, which all accounts share.

## What is included

- **Websites:** PHP (7.4 to the newest release, chosen per website), static files, reverse proxy to an application, redirects, subdomains, aliases, password protected folders, logs, traffic, one-click WordPress
- **HTTPS:** Let's Encrypt with automatic renewal, your own certificate, or self-signed
- **Applications:** cards for Node.js, Express, Next.js, Nuxt, Flask, FastAPI, Bun and Go, or your own project as a ZIP file. Bots and background programs need no domain. The panel installs the language and the libraries, connects a domain or subdomain and starts the program. Every application can have its own processor and memory limit, can be reinstalled or started over, and needs no Docker. Every instance has a page of its own with live and past use, a console that shows its output and sends lines to it, variables, domains and settings. The console reaches only the program itself, never a command line of the server. A plan sets who may use them and how many, and a single account can be allowed or refused
- **Discord bots:** a ready bot in Node.js (discord.js) or Python (discord.py). Enter the token, and the panel checks it at Discord, installs the bot and starts it. Slash commands, automatic replies, a welcome message, the status and the invite link are made in the panel without code, and own code can be added at any time
- **Walls around applications:** on Linux each new application only reaches its own folder, not the other websites of its account, other customers or the panel. This uses Landlock and seccomp of the kernel (5.13 or newer) and holds for everything the program starts. Programs cannot reach the ports of other customers' applications, and nothing of them stays behind when they stop. Applications from before this version keep access to the files of their account until you switch that off in their settings
- **GitHub:** a website or application follows a branch and updates itself on every push (signed webhook), and can go back to an earlier version. Private repositories need an access token, which is stored encrypted
- **Check and repair:** finds out why a website does not work (DNS, HTTPS, files, permissions, PHP errors, application), says so in plain words and offers a button for the repair
- **Maintenance mode:** visitors see a notice, while the owner opens the website with a private link
- **Moving in from Plesk or DirectAdmin:** upload a backup file, see what is inside and choose what comes along: websites, databases, mailboxes with their mail, forwarders, DNS, certificates and scheduled tasks. Administrators import whole accounts with their resellers, resellers import customers within their plan, customers import into their own account. See **Backups > Move from another panel**
- **Request filter:** turns away SQL injection, scripts in addresses, access to files outside of the website, known attacks on WordPress, web shells in uploads and attack tools before they reach a website. It can only record instead, and each website can let single paths through
- **File check:** looks for foreign code in new files right away and in all files every day. Dangerous files can be put in quarantine, by hand or automatically. Foreign code can be taken out of a PHP file, and the original is kept
- **Security:** one page with everything that was stopped or found, for a customer's own websites, a reseller's customers or the whole server
- **Protection:** every visitor address has a share of connections and requests. Floods, slow connections and password guessing are stopped, and whoever keeps trying is blocked for a while in the firewall of Linux (nftables). Networks on the DROP list of Spamhaus are kept out, and password guessing for SSH can be stopped too (off at first). See **Security and backups > Firewall**
- **Announcements** at the top of the panel, with beginning and end, for everybody, customers or resellers
- **Resource use:** accounts ranked by processor and memory over a day, a week or a month
- **Overview:** load of the server, traffic, disk space and what needs attention, as graphs and tables, for administrators and customers
- **Databases:** MariaDB or an external MySQL server, users, a table editor (filter, sort, change cells and rows), structure, SQL editor, import and export as SQL or CSV. The **phpMyAdmin** button opens a database without a second sign in
- **Files:** an explorer with drag and drop, copy, cut and paste, search, permissions, zip and unzip, and a trash that keeps deleted files for 30 days; a code editor with tabs, file tree, find and replace and search in all files; FTP accounts
- **Mail:** mailboxes, forwarders, IMAP and POP3 for Outlook and phones, receiving over SMTP. A built-in webmail with search, stars, drafts, Cc and Bcc, replies, forwarding and attachments, and Roundcube as a second webmail that opens a mailbox without a password. The API reads, sends, saves drafts, marks, moves and deletes mail, and AIs get the same as MCP tools.
- **Sending mail out:** either directly to the receiving servers (a queue on disk, MX lookup, retries for three days, then a bounce to the sender) or through an SMTP server such as Amazon SES. Every domain gets a DKIM key, and its DKIM and DMARC records are added to its zone. **Server > Mail server** checks outgoing port 25, the host name and reverse DNS, and **Email > Check mail records** compares MX, SPF, DKIM and DMARC with what the internet sees.
- **View switch:** an administrator can switch between Admin and User view, a reseller between Reseller and User. In User view the panel answers as for a customer: only the account's own websites, mail and files.
- **DNS** server and record editor, **scheduled tasks**, **backups** of everything, only the files or only the databases (SQL), with restore of everything, single files or single databases, import of any .zip file into a website and its databases, by hand or automatically (every 6 or 12 hours, daily, weekly or monthly, for all accounts or for one), with encrypted copies on Google Drive
- **Support tickets** between customers, resellers and the administrator
- **Branding:** name, logo, colour and own address per reseller
- **MCP:** every customer can connect an AI such as Claude or ChatGPT to the own account, by signing in (OAuth) or with a key. A connection may only look, or look and change, which includes building websites and running commands. It reaches one account, has no tools to delete websites, databases or backups, and every change is written down. An administrator decides who may use it. AIs on the internet need the panel to be open under a domain with HTTPS
- **API** for other programs, with tokens that can be read-only. The page **API access** lists the calls with examples
- **Look:** four layouts (sidebar, icon bar, top menu, icon cards), light and dark, colours, English and Thai, quick search with Ctrl+K. Administrators and resellers choose the look their accounts begin with
- **Helpers:** customers invite somebody to work on chosen websites. They choose what is allowed (files, settings, databases, email, DNS) and can end it at any time. The helper has an account of their own and never sees the customer's password
- **Passkeys:** sign in with a finger, a face or the code of the device. Needs HTTPS and a panel address with a name
- **Forgotten passwords:** a link by email, or the code of two-step sign in for people who cannot open their mailbox. Two-step sign in is set up with a QR code or with the key as text, and comes with ten recovery codes
- **Your own safety settings** under **Profile and security:** sign in only with a passkey, only from chosen networks or on one device at a time, sign out after a chosen time, ask for the password before important steps, choose the warnings and how they arrive, and see everything that happened in the account. The first page says what is still missing
- **Speed of databases:** the page **Speed** of a database lists slow queries, says why they are slow and adds the index that helps with one click
- **Monthly report** by email and in the panel: visitors, space, stopped attacks and backups
- **Settings** of the server by subject, with a search: PHP limits, mail limits, passwords and sessions, who must use two-step sign in, what customers may do, protection and how long history is kept
- Sign-in throttling, activity log, a history of sign ins and failed attempts, signed-in devices that can be signed out one by one, and an email on a sign in from a new device or network

## Moving in from Plesk or DirectAdmin

1. Make a full backup in the old panel, without a password, and download it. DirectAdmin writes `.tar.gz` or `.tar.zst` files, Plesk one `.tar` file.
2. Open **Backups > Move from another panel** and upload it. Files over 1 GB are better brought by FTP first.
3. Choose the accounts and websites, and start. The page shows the progress, then a report.
4. Look at the websites here, then change the nameservers or DNS records at your registrar.

Good to know:

- Account and mailbox passwords keep working when the backup holds them in a usable form. All others get a new password, which the report shows.
- Database names begin with the name of the account here. Names and folder paths in common settings files such as `wp-config.php` and `.env` are changed to match.
- Scheduled tasks arrive turned off. FTP accounts, PostgreSQL databases and settings of the old panel are not imported.
- Uploaded backups are removed after the import, or after three days.

## Configuration

`config.toml` is written on the first start and holds the address and all ports. Restart the panel after a change. The Linux installer has already opened the panel to the network, unless you used `--local`.

The default `bind = "127.0.0.1"` means that only this PC can reach it. To serve other computers:

1. Set `panel_tls = true` and `bind = "0.0.0.0"`.
2. Allow the ports you need in the firewall: 80 and 443 for websites, 8880 for the panel, 8881 for phpMyAdmin, 8882 for Roundcube, 53 for DNS, 25, 465, 587, 993 and 995 for mail, 21 and 50000-50100 for FTP.
3. Enter the host name and public IP address in **Settings**.

If a port is taken by another program, such as IIS on port 80, that service shows an error under **Services** and the rest keeps running.

## Encrypted FTP and mail

FTP uses "Explicit FTP over TLS", mail uses SSL/TLS on 993 (IMAP), 995 (POP3) and 465 (SMTP), or STARTTLS on 587. Each domain uses its own certificate, so get one from Let's Encrypt first; otherwise mail programs show a warning. Sign in without encryption is refused unless you allow it in **Settings**.

## Protection against attacks

The page **Security and backups > Firewall** shows who is blocked right now and why. The limits are under **Server > Settings > Protection**.

- One address may make 80 requests per second, with short peaks of 800, and hold 150 connections. Whoever keeps going over this is blocked for 10 minutes, longer when it happens again, up to a day.
- 30 wrong passwords within 15 minutes, at the panel, FTP, mail or a protected folder, block an address for an hour. A single account is also guarded against guesses from many addresses.
- Connections that send nothing, or an upload byte by byte, are ended. The name server limits its answers, so it cannot be used to attack others.
- Addresses of Cloudflare are shared by many visitors. They get higher limits and are never blocked.
- Trust the address of your own office, on the same page, or turn the protection off in the settings. Should you ever lock yourself out, `systemctl restart sorapanel` removes all automatic blocks.
- On Linux the ports of applications (20001 to 29999) are closed to the outside, because visitors use the domain. Programs of customers cannot send mail directly over port 25, only through the mail server of the panel.

This stops attacks that try to exhaust the server. An attack that fills the whole network line has to be stopped by your hosting company or by a service in front of the server.

The panel does not change the settings of SSH. Sign in with a key and turn passwords off there.

## Google Drive

Only the administrator connects it, with an OAuth client of your own. The steps are on the **Google Drive** page. Copies are encrypted before they leave the server. Save the **recovery key** somewhere else: without it nobody can open the copies, for example after this server is lost.

## Lost password on Windows

Stop the panel, then run this. It prints a new password and turns two-step sign in off.

```powershell
.\target\release\sorapanel.exe reset-admin
```

## Your data

Everything is in `data`: `panel.db` (settings and accounts), `homes` (website files), `mysql`, `mail`, `backups` and `secret.key`. Stop the panel before you copy the folder. Without `secret.key` the stored passwords cannot be read, so keep it with the copy and keep it private.

## Read this before selling hosting to strangers

- **On Windows all customers run as the same user.** PHP is held in its account folder with `open_basedir` and blocked functions, and file access in the panel is checked. This is weaker than the separate users on Linux, so use Linux for strangers.
- **The plan option for applications and commands lets a customer run any program.** On Windows it has the rights of the panel, so give it only to people you trust. On Linux it has the rights of that customer, but can still use the network and the ports of other programs on the server.
- On Windows, run the panel as the service or as a normal user, not as an administrator.
- `.htaccess` files are not read. Clean links work with the "Send unknown addresses to index.php" setting.
- The disk limit is enforced for uploads through the panel and FTP. Files written by PHP or an application can go over it.
- Backups hold files and databases, not mail. They are on the same disk unless you turn on Google Drive.
- Started with `start.bat`, the panel stops when you sign out of Windows. Install the service on a server.

## Tests

```powershell
cargo test
```

The end-to-end tests need Node.js and a running panel with a **new, empty** data folder. They do the first setup themselves.

```powershell
node tests/e2e.mjs http://127.0.0.1:8880 data
```

`tests/mcp.mjs` covers SQL backups, the import of .zip files, the AI connections and building websites through them, with stand-ins for Composer, WP-CLI and WordPress. `tests/features.mjs` covers encryption, IMAP, limits, tickets, branding, the API and Google Drive with a stand-in for Google. Its usage is at the top of the file.

`tests/mail.mjs` covers the mail API, drafts, the queue for sending directly, DKIM and DMARC records, the sign in history, signing out a device and the view switch. Its usage is at the top of the file.

phpMyAdmin has its own test. It makes two accounts and removes them again.

```powershell
node tests/phpmyadmin.mjs http://127.0.0.1:8880 YOUR_ADMIN_PASSWORD
```

`tests/apps.mjs` also needs root, a Linux server and the internet. It creates every kind of application, visits it through its domain and checks limits, rights, reinstalling and deleting.

`tests/care.mjs` covers GitHub (with a stand-in), the console, maintenance mode, check and repair, partial restore, the security check, announcements, resource use and default looks.

`tests/security.mjs` attacks a test panel: every API address without signing in, with the wrong role and with the things of another account, then tricks with paths, links and mail, password guessing, floods and slow connections. It needs root.

`tests/bots.mjs` covers programs without a domain, Discord bots with a stand-in for Discord, the walls around applications and scheduled tasks.

`tests/moving.mjs` makes backups as DirectAdmin and Plesk write them and imports them as administrator, reseller and customer. `tests/shield.mjs` covers the request filter, the check of new files, cleaning, incidents and the lists of the firewall. Both run on a fresh test panel on Linux as root.

`tests/door.mjs` covers forgotten passwords, two-step sign in, recovery codes, passkeys, helpers, what people decide about their own account, slow queries, the monthly report and the settings of the server. It also needs `SORA_TEST_REPORTS=1` for the panel.

`tests/linux.mjs` runs as root on a Linux server and checks the separation of accounts, links that lead out of a home, limits and PHP mail().

The Linux version was tested on Debian 13. On Ubuntu 24.04 only the start of the program and the availability of all packages were checked, not a full installation.

Not tested against the real thing: GitHub, the Windows service and Windows Server, Google Drive, an outgoing mail server, delivery to Gmail and Outlook (port 25 of the test server is closed), Roundcube with real users, Outlook and phones, the WordPress and WP-CLI downloads and an external MySQL server.
