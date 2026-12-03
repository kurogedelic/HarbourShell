# Add your remote, add your Unit

Harbour names what it sees from small tables in [`assets/data/`](../assets/data/). They are plain
text, one row per thing, and anyone can add to them. You need no Rust: a Cardputer Zero and the
remote or the Unit in your hand are enough. ([日本語](CONTRIBUTING-DATA.ja.md))

| Table | What it names | Where it comes from |
| --- | --- | --- |
| `irdb.tsv`, `irdb-raw.tsv` | buttons of TVs, lights, fans… | built from [Flipper-IRDB](https://github.com/Lucaslhm/Flipper-IRDB) (CC0) by `tools/build_irdb.py` |
| `ir-ac.tsv` | what an air conditioner's frame says (on, mode, temperature, fan) | written for Harbour |
| `i2c.tsv` | who may answer at an I2C address | written for Harbour from datasheets |

Once a change is on `main`, every Harbour can pick it up with Interceptor's menu, "IR: update the
tables (internet)". No new version is needed.

## A remote Harbour does not name

1. Interceptor > Wireless > IR. Point the remote at the Cardputer Zero and press each button once,
   slowly.
2. Press **S**. The list is saved as a CSV in Documents (`code`, `button`, `remotes`, `edges`).
3. Open an issue with **"A remote to add"** and attach the CSV. Say the maker, the model printed
   on the remote, and which button you pressed in which row.

If the codes are decoded (NEC, Samsung, Sony, RC5 / RC6, Panasonic), the best home for them is
Flipper-IRDB itself: everyone who uses it gets them, and Harbour picks them up the next time the
table is built. We can send them there for you if you like; say so in the issue.

## An air conditioner

An air conditioner sends its whole state in one long frame, so a table of buttons cannot name it.
`ir-ac.tsv` says where each value sits in a maker's frame. To add a maker:

1. Capture as above, but change **one thing at a time**: power on and off; each mode; 18, 19, 20 …
   degrees; each fan speed. Write down, row by row, what you set.
2. Open an issue with **"An air conditioner to add"** and the CSV and notes. Working out the bytes
   is our part; you only need the remote.

## A Grove Unit or an I2C chip

1. Plug it in. Devices > I2C lists every address that answers.
2. If the address shows no name, or a wrong one, open an issue with **"An I2C device to add"**:
   the address, the Unit or chip name, and a link to its page or datasheet.

Or edit `assets/data/i2c.tsv` yourself and send a pull request. One row per device and address;
a row looks like this:

```
# address	name	kind	reads
44	ENV IV Unit (SHT40)	M5	temperature, humidity
```

`address` is hex without `0x`; `kind` is `M5` for an M5Stack Unit you plug into Grove, `chip` for
a bare part. Write rows from the maker's own pages; do not copy another project's list.

## Checking a change

```sh
cargo test --release -- irproto i2cdb
```

The tests read the tables and fail on a malformed row.
