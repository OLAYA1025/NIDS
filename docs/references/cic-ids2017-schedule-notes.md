# CIC-IDS2017 attack schedule (notes for flow labeling)

Compiled by the document reader. The official times come from the UNB page [S1]. The tuned windows come from Engelen et al. [S2, S3], who re-labelled the dataset because the official windows did not reproduce the original flow counts. All times are local lab time (see Timezone). The table cells paraphrase the sources.

## Network (from S1)

- Attacker Kali: 205.174.165.73. Attacker Windows 8.1 hosts: 205.174.165.69, .70, .71.
- Firewall: external 205.174.165.80, internal 172.16.0.1. DNS/DC: 192.168.10.3.
- Main victim web server (Ubuntu 16, Apache): public 205.174.165.68, LAN 192.168.10.50.
- Ubuntu 12 server (Heartbleed victim): public 205.174.165.66, LAN 192.168.10.51.
- **NAT matters for labeling.** In the captured traffic, attacks from outside appear with source **172.16.0.1** (the firewall's inside interface) and destination **192.168.10.50**. Engelen's labeling code matches src=172.16.0.1, dst=192.168.10.50 for every in-scope attack below [S3].

## Monday, 3 July 2017

| Attack | Start | End | Attacker | Victim | Source |
|---|---|---|---|---|---|
| None (benign only) | 09:00 (capture start) | ~17:00 | – | – | S1 |

The 17:00 end on Monday is UNCONFIRMED. S1 gives 17:00 only for the end of the whole capture on Friday.

## Tuesday, 4 July 2017 (in scope: FuerzaBruta)

| Attack | Official start–end (S1) | Engelen tuned window (S2/S3) | Attacker (public / as seen in PCAP) | Victim (public / LAN) |
|---|---|---|---|---|
| FTP-Patator | 09:20 – 10:20 | 09:17:00 – 10:30:00 | 205.174.165.73 / 172.16.0.1 | 205.174.165.68 / 192.168.10.50 |
| SSH-Patator | 14:00 – 15:00 | 13:00:00 – 16:11:00 | 205.174.165.73 / 172.16.0.1 | 205.174.165.68 / 192.168.10.50 |

## Wednesday, 5 July 2017 (in scope: DoS)

| Attack | Official start–end (S1) | Engelen tuned window (S2/S3) | Attacker (public / PCAP) | Victim (public / LAN) |
|---|---|---|---|---|
| DoS slowloris | 09:47 – 10:10 | 02:23:00 (sic) – 10:12:59 | 205.174.165.73 / 172.16.0.1 | 205.174.165.68 / 192.168.10.50 |
| DoS Slowhttptest | 10:14 – 10:35 | 10:13:00 – 10:38:00 | same | same |
| DoS Hulk | 10:43 – 11:00 | 10:39:00 – 11:09:00 | same | same |
| DoS GoldenEye | 11:10 – 11:23 | 11:10:00 – 11:23:00 | same | same |
| Heartbleed (OUT OF SCOPE) | 15:12 – 15:32, port 444 | 15:11:00 – 15:33:00, dst port 444 | 205.174.165.73 / 172.16.0.1 | 205.174.165.66 / 192.168.10.51 |

The 02:23 AM start for slowloris in S2/S3 is written that way in both the table and the code. It looks like a deliberately wide lower bound or a typo. In practice it means "anything from this attacker to this victim before 10:13". The intent is UNCONFIRMED.

S1 also lists the firewall hop for Heartbleed as 172.16.0.11 on the attack path and 172.16.0.1 on the reply path. That is probably a typo on the page. S3 uses 172.16.0.1.

## Friday, 7 July 2017 (in scope: PortScan, DDoS)

| Attack | Official start–end (S1) | Engelen tuned window (S2/S3) | Attacker (public / PCAP) | Victim (public / LAN) |
|---|---|---|---|---|
| Botnet ARES (OUT OF SCOPE) | 10:02 – 11:02 | 09:30:00 – 12:59:59 (TCP port 8080, special host rules) | 205.174.165.73 | 192.168.10.15, .9, .14, .5, .8 |
| PortScan, firewall rules on | many 1–3 min slots from 13:55 to 14:35 (13:55–13:57, 13:58–14:00, 14:01–14:04, 14:05–14:07, 14:08–14:10, 14:11–14:13, 14:14–14:16, 14:17–14:19, 14:20–14:21, 14:22–14:24, 14:33, 14:35) | 12:30:00 – 15:40:00 (one window covering both phases) | 205.174.165.73 / 172.16.0.1 | 205.174.165.68 / 192.168.10.50 |
| PortScan, firewall rules off | nmap variants sS, sT, sF, sX, sN, sP, sV, sU, sO, sA, sW, sR, sL, sI, b, from 14:51 to 15:29 | (same window as above) | same | same |
| DDoS LOIT | 15:56 – 16:16 | 15:40:00 – 16:30:00 | 205.174.165.69, .70, .71 / 172.16.0.1 | 205.174.165.68 / 192.168.10.50 |

S1 calls the PortScan and DDoS victim "Ubuntu16", but gives the IP 205.174.165.68 / 192.168.10.50, the same machine as the web server. S3 labels PortScan without the payload filter, and labels it only by the src/dst IP pair and the time window.

Thursday (web attacks and infiltration) is OUT OF SCOPE and not extracted, apart from what S1 lists.

## Timezone

- S1 gives times as plain clock times with no zone. The lab was at UNB in Fredericton, New Brunswick. In July that is Atlantic Daylight Time, **ADT = UTC−3**.
- S3 confirms this in a code comment: CICFlowMeter converts PCAP timestamps from New Brunswick time to the time of whatever host runs it. The code subtracts `TIME_DIFFERENCE = 5 h`, which matches a Belgian host on CEST (UTC+2) minus ADT (UTC−3). So the tuned windows are New Brunswick local time.
- PCAP packet timestamps are Unix epoch values, which are UTC by definition. To compare: **UTC = listed time + 3 h** (e.g. FTP-Patator 09:20 ADT = 12:20 UTC on 2017-07-04). With Python, convert epoch values with `ZoneInfo("America/Moncton")` or a fixed UTC−3 offset. Never use the machine's local zone.
- No source states that the epoch values in the PCAPs are themselves offset from UTC. I checked this by reasoning only, not on the data, so it is UNCONFIRMED until we check that the first Monday packet falls near 09:00 ADT (12:00 UTC).

## Known discrepancies

1. S2 says the official windows on S1 are not accurate and do not reproduce the original labels. Engelen et al. tuned the windows by hand until the flow counts per class roughly matched the originals. For FTP-Patator, SSH-Patator, slowloris, Hulk, PortScan and DDoS, the tuned windows are wider than or shifted from the official ones (table above).
2. Flow direction: CICFlowMeter v3 ended a TCP flow at the first FIN, and after a timeout it kept the old direction. As a result, some attack flows look like victim→attacker and were labelled BENIGN in the original CSVs [S2]. This affects CICFlowMeter, not nfstream, but labeling by direction alone should be done with care.
3. "Attempted" flows: S3 marks TCP attack flows with no forward payload as "X - Attempted". The authors moved them to BENIGN for their benchmarks. PortScan is exempt from this rule [S3].
4. DoS Hulk is largely ineffective. Because of a Python urllib2 issue, the tool sent `Connection: close`, so the server kept answering. Hulk still produced about 158k flows, compared with about 1.7k–7.6k for the other DoS tools. S2 advises against treating it as a normal malicious class [S2].
5. Shortcut-learning risk: with Apache KeepAliveTimeout 5 s and the server Timeout setting, timing artifacts can show up in the GoldenEye, slowloris and Slowhttptest features [S2].
6. In S1 the SSH-Patator entry is written "14:00 – 15:00 p.m." (24-hour time with "p.m." added). That is harmless but sloppy. Read it as 14:00–15:00.
7. The original CSVs reportedly use 12-hour timestamps without AM/PM. That is a common claim in secondary sources, which I did not verify: UNCONFIRMED.

## PCAP files and download

- S1 lists one capture per day: Monday 11.0 GB (benign), Tuesday 11 GB, Wednesday 13 GB, Thursday 7.8 GB, Friday 8.3 GB. S2 confirms "5 files in total, one for each day".
- File names: `Monday-WorkingHours.pcap`, `Tuesday-WorkingHours.pcap`, `Wednesday-WorkingHours.pcap`, `Thursday-WorkingHours.pcap`, `Friday-WorkingHours.pcap`. The `<Day>-WorkingHours.pcap` pattern appears in S3's code, which reads `<Day>-WorkingHours.pcap_Flow.csv`. The exact names on the download server are UNCONFIRMED.
- Download: S1 has a "Download this dataset" link that leads to a registration form. A direct fetch of `cicresearch.ca/CICDataset/CIC-IDS-2017/...` redirected to the UNB datasets index, so the direct PCAP URL is UNCONFIRMED. The CSV archives are named `GeneratedLabelledFlows.zip` and `MachineLearningCSV.zip` [S1].
- Downloading requires user confirmation (AGENTS.md). Data goes to `data/raw/`.

## Sources

- [S1] UNB CIC, "Intrusion detection evaluation dataset (CIC-IDS2017)": https://www.unb.ca/cic/datasets/ids-2017.html (official schedule, IPs, NAT path, file sizes).
- [S2] Engelen, Rimmer, Joosen, "Troubleshooting an Intrusion Detection Dataset: the CICIDS2017 Case Study", IEEE SPW/WTMC 2021, extended documentation: https://intrusion-detection.distrinet-research.be/WTMC2021/extended_doc.html (tuned windows, discrepancies).
- [S3] Engelen et al. labeling code: https://raw.githubusercontent.com/GintsEngelen/WTMC2021-Code/main/labelling_CSV_flows.py (exact windows, the IP pairs used, TIME_DIFFERENCE and the timezone comment). Repo: https://github.com/GintsEngelen/WTMC2021-Code
- [S4] Sharafaldin, Lashkari, Ghorbani, ICISSP 2018: https://www.scitepress.org/Papers/2018/66398/66398.pdf. The PDF could not be parsed by the fetch tool, so the paper was **not** used to cross-check: UNCONFIRMED.
- Newer relabelled versions: S2's site points to a 2022 update (CNS 2022, https://github.com/GintsEngelen/CNS2022_Code). I did not read it.

Content was paraphrased for compliance with licensing restrictions.
