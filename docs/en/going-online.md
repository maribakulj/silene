# Putting a server online

*[En français](../mettre-en-ligne.md)*

For the person who has a Linux machine and a name, and nothing else. Whoever prepares the catalogue has [a page of their own](guide/online.md).

You need:

- a Linux machine with systemd that is always on: Debian 12, Ubuntu 22.04, Fedora, Rocky 9, openSUSE Leap 16, or later, on an x86-64 processor;
- a name, such as `catalogue.your-museum.org`, that leads to this machine;
- ports 80 and 443 open to it.

Silene never opens a port, a firewall or a tunnel itself. If one is missing, it says so.

## Two commands

Install the package:

| System | Command |
|---|---|
| Debian, Ubuntu | `sudo apt install ./silene-…-linux-x64.deb` |
| Fedora, Rocky, Red Hat | `sudo dnf install ./silene-…-linux-x64.rpm` |
| openSUSE | `sudo zypper install --allow-unsigned-rpm ./silene-…-linux-x64.rpm` |

Then:

```sh
sudo silene online catalogue.your-museum.org
```

Silene starts its service, checks the name and the ports, shows the terms of the authority that issues the certificates (Let's Encrypt), waits for your agreement, gets the certificate and prints a single-use address, valid for 30 minutes. Open it: everything else happens in the browser, including taking up a catalogue prepared elsewhere. For another way in: `sudo silene open --print`.

If you would rather do everything in the browser, start the service alone:

```sh
sudo systemctl enable --now silene
sudo silene open --print
```

The address it prints is then `http://127.0.0.1:7453`, visible from that machine only. From your own computer, go through SSH: `ssh -L 7453:127.0.0.1:7453 you@the-machine`.

### Keeping the access

The access opened by this address lasts twelve hours, and ends when Silene restarts. Whoever runs the catalogue does not have to ask for a code every day: once in, they choose **Keep the access on this browser**, in **Maintenance**. It then lasts 90 days after each visit, even if Silene restarts. The same page lists the browsers that kept the access, with their last visit, and can take it away from one of them or from all.

## When the name or the ports are not right

```sh
sudo silene online catalogue.your-museum.org --check    # checks, changes nothing
sudo silene online catalogue.your-museum.org --letter   # the request to the IT department
sudo silene online                                      # how the address is doing
```

The letter says what to open, to which machine and why.

| What Silene says | What to do |
|---|---|
| The name is unknown, or leads elsewhere | correct the DNS record. A change can take hours to be seen everywhere |
| Another program uses port 80 or 443 | there is already a web server: see below |
| The port is closed, seen from outside | open the port in the firewall, or forward it to this machine |
| The machine could not reach itself | this is only a doubt: some networks forbid it. You can go on |
| The owner of this name does not let this authority give it a certificate | add the authority to the CAA record of the domain, or use the institution's certificate |
| The authority gives no certificate for this name | check the name; if it is right, use the institution's certificate |
| Too many certificates were requested for this name | wait a few hours; nothing else helps |

Silene asks for the certificate directly. A machine that can only reach the Internet through a mandatory proxy cannot get one this way: use a certificate of the institution.

## There is already a web server

Leave HTTPS to it, and have it pass the name on to Silene. In `/etc/silene/config.toml`:

```toml
public_url = "https://catalogue.your-museum.org"
```

Then `sudo systemctl restart silene`. With nginx:

```nginx
location / {
    proxy_pass http://127.0.0.1:7453;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    client_max_body_size 4g;
}
```

If that server is on another machine, also give `address`, where Silene listens, and `proxies`, the address of the web server: without it, all visitors would look like one, and share the same limit on requests.

## The institution's certificate

```sh
sudo silene online catalogue.your-museum.org --certificate chain.pem --key key.pem
```

The chain starts with the certificate of the site, followed by those of its authority. The key must not have a password. Silene refuses a certificate made for another name, one that has ended, or one whose key does not match, and then keeps the one in place. The same command gives the next one, without a restart: the tool that renews it can run it. Silene does not renew it itself.

An internal authority that speaks the ACME protocol also works: see `[online]` in `/etc/silene/config.toml`.

## What Silene then does by itself

- **The certificate** is renewed at two thirds of its life. If that fails, the old one stays in place, Silene tries again and says so on the page and in `sudo silene online`.
- **A crash**: the service starts again within two seconds, with the same certificate.
- **A backup a day**, in `/var/lib/silene/backups`; the last seven are kept. They hold neither the files that were sent, nor the previews of photographs, nor the passwords of the sources, nor the certificate.

**These backups are on the same machine: they are lost with it.** Have that folder copied elsewhere by the institution's backup tool. The service may only write in `/var/lib/silene`. They are not encrypted. Before taking up another catalogue or putting a backup back, Silene keeps a copy of what is replaced (`silene-before-restore-…`), with the files that were sent if they are replaced too. It erases it after thirty days.

`sudo silene doctor` checks everything: the state, the public address, the last backup.

## Putting a backup back

```sh
sudo systemctl stop silene
sudo silene restore /var/lib/silene/backups/silene-daily-….zip
sudo systemctl start silene
```

If the backup would make public something that no longer is, the site stays closed until you answer: open the administration, which lists it. To answer beforehand: `sudo silene restore … --publish`. One question is still asked: which records were hidden, if the catalogue being replaced is too damaged to tell. The settings of the machine never come from a backup.

Root starts the command, but the service touches its folder, under its own account.

What the backup replaces is kept in the same folder for thirty days. The certificate and the address stay in place. On a new machine: install the package, restore, then `sudo silene online` with the name. The passwords of the sources have to be typed again, and the files that were sent have to be given again at the next change; until then, what was published stays so. For a backup that holds them: `sudo silene backup copy.zip --files`.

## Taking up a catalogue prepared on another computer

In the browser, **Take up a catalogue prepared elsewhere**. Or, with the service stopped, `sudo silene import transfer.zip`. The file can come from Windows, macOS or Linux.

Nothing is public before you agree: the administration shows what would become so, source by source. `--publish` agrees beforehand. A source read from a file or a folder of the other computer keeps its records, but is no longer updated: send the file, or point to a folder of the server. Settings that belong to the other computer, such as its address and port, do not follow.

## A folder where a software leaves its exports

A collection software can leave an export on the server every night, and Silene reads it again by itself. Of the machine, the administration only reads the folders named in `/etc/silene/config.toml`, at the top of the file, before the first line in square brackets:

```toml
folders = ["/srv/export"]
```

Then `sudo systemctl restart silene`. The service must be able to read the folder and its files; it writes nothing there. It does not see `/home`. If not everyone may read the folder, `sudo systemctl edit silene` gives the service the group that may:

```ini
[Service]
SupplementaryGroups=that-group
```

## Taking the address away

```sh
sudo silene online --off
```

The site is no longer served at that address, and the key is erased. The catalogue stays.

## Monitoring

Silene can give its measurements (requests, delays, readings, records published, refused or unreadable) to a tool such as Prometheus: `metrics = "127.0.0.1:9464"` and `metrics_key_file = "/run/credentials/silene.service/metrics"` in `/etc/silene/config.toml`, then `sudo systemctl restart silene`. They are at `http://127.0.0.1:9464/metrics`, for whoever sends the key (`Authorization: Bearer …`), and never at the public address. Before that, make the key, which only root can read and which systemd hands to the service:

```sh
openssl rand -hex 32 | sudo install -m 600 /dev/stdin /etc/silene/metrics.key
sudo mkdir -p /etc/systemd/system/silene.service.d
printf '[Service]\nLoadCredential=metrics:/etc/silene/metrics.key\n' | sudo tee /etc/systemd/system/silene.service.d/metrics.conf
sudo systemctl daemon-reload
```

## What the outside sees

On ports 80 and 443, the public reaches the public pages and the data interface. The administration needs a session opened by a single-use code, or a browser that kept the access. Port 80 only serves to prove the name and to send visitors to HTTPS. The service is not root: it may open these two ports and write in its own folder, nothing else.

The name of the site appears in the public logs of certificates: that is how all these authorities work.
