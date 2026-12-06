# Ant Esports GM320 RGB (Instant A825) Hardware Dumps & HID Protocol

Developer reference for building open-source drivers, tools, or remappers for the **Ant Esports GM320 RGB** (Instant Microelectronics **A825** controller) without having to dump or reverse-engineer a physical unit from scratch.

---

## Included Reference Files

| File | Description |
|---|---|
| [`gm320_flash_0x00_0x0100.bin`](gm320_flash_0x00_0x0100.bin) | Raw 256-byte factory flash dump (`0x0000..0x00FF`) captured via HID Feature Reports |
| [`gm320_flash_0x00_0x0100.json`](gm320_flash_0x00_0x0100.json) | Same 256-byte dump formatted as hex string + 8-byte blocks with VID/PID metadata |
| [`crates/mouse-devices/assets/gm320_shape.json`](../../../crates/mouse-devices/assets/gm320_shape.json) | Vector mouse body, thumb rest, RGB strip polygon, wheel ribs, button hitboxes, and callout anchors |

---

## 1. USB & HID Endpoints

| Property | Value |
|---|---|
| **USB Vendor ID (`VID`)** | `0x30FA` |
| **USB Product ID (`PID`)** | `0x1440` (also `0x1040` on variant firmware) |
| **Configuration / Flash Interface** | `usage_page = 0xFF01`, `usage = 0x01` |
| **Hardware Button / DPI Event Stream** | `usage_page = 0xFF00` (Input Report ID `0x06`) |
| **Feature Report ID & Length** | Report ID `0x07`, fixed `8` bytes (`[0x07, ...]`)|

All flash reads, flash writes, and live lighting commands are sent over **HID `SET_FEATURE` / `GET_FEATURE`** on the `0xFF01` interface using 8-byte packets beginning with `0x07`.

---

## 2. Low-Level Flash Access Protocol (`cmd = 0x18`)

Every flash transaction uses the 8-byte packet layout:
```text
Byte 0: 0x07               (Report ID)
Byte 1: 0x18               (Flash command family)
Byte 2: sub_cmd            (0x00, 0x03, 0x05, 0x09, 0x10)
Byte 3: index              (0..7 within 8-byte page)
Byte 4: addr_lo            (address & 0xFF)
Byte 5: addr_hi            ((address >> 8) & 0xFF)
Byte 6: value              (byte value when staging write)
Byte 7: last_idx           (n - 1; e.g. 7 for an 8-byte block)
```

### Sub-commands (`Byte 2`)
| `sub_cmd` | Operation | Sequence |
|---|---|---|
| `0x00` | Prepare / close flash window | Sent before reading (`addr`, all `0`) and after read/write/apply (`addr = 0`) |
| `0x05` | Stage byte for read | Send `SET_FEATURE` with `index = 0..n-1, last_idx = n-1`, wait ~2 ms, call `GET_FEATURE` (`buf[1]` returns byte) |
| `0x03` | Stage byte for write | Send `SET_FEATURE` once per byte `i = 0..n-1` with `val = data[i], last_idx = n-1` |
| `0x09` | Commit staged write to flash | Send `SET_FEATURE` once with `index = 0, val = 0, last_idx = n-1` |
| `0x10` | Apply flash to live MCU | Send `SET_FEATURE` (`addr = 0`), wait ~60 ms, then send `0x00` close |

> **CRITICAL SAFETY LOCK (`0x00..0x07`):**  
> Bytes `0x00..0x07` contain the flash signature (`0x5A ?? 0xA5`) and USB PID/VID (`40 14 FA 30 10` in the dump). **Never overwrite bytes `0x00` or `0x02..0x07`**—corrupting them can permanently brick USB enumeration. Only byte `0x01` bits `5..6` change to select the active onboard profile (`0..3`). All other config/macro writes are confined to `0x08..0x0F1F`.

---

## 3. Flash Memory Map (`0x0000 .. 0x0F20`)

Multi-byte integers are **little-endian**. Color nibbles are **4-bit active-low inverted** (`nibble = 15 - round(channel / 17.0)` -> `channel = (15 - nibble) * 17`).

| Address Range | Size | Field / Purpose |
|---|---|---|
| `0x00..0x07` | 8 B | **Header (`LOCKED`):** `0x00 = 0x5A`, `0x02 = 0xA5`, `(byte[0x01] >> 5) & 0x03` = Active Profile (`0..3`), `0x03..0x07 = 40 14 FA 30 10` |
| `0x08..0x10` | 9 B | **Profile 0 (`Office`)** button slots `0..8` |
| `0x13` | 1 B | **DPI bit 4 flags** for stages `0..5` (bit `s` = MSB of 5-bit DPI code) |
| `0x15..0x17` | 3 B | **DPI bits 0..3 nibbles:** `0x15` high=S0, low=S1; `0x16` high=S2, low=S3; `0x17` high=S4, low=S5 |
| `0x18` | 1 B | **Active DPI Stage** (`bits 0..2`, `0..5`) |
| `0x19` | 1 B | **DPI Stage Enable Mask** (`bits 0..5`; at least one bit must remain `1`) |
| `0x1A..0x1B` | 2 B | **Rapid-fire repeat interval** (`u16 * 8 ms`, range `1..37` -> `8..296 ms`) |
| `0x1C` | 1 B | **LED mode & speed:** `bit 7 = 1`, `bits 4..6 = mode[0..2]`, `bit 3 = 1` (Button Response mode 12), `bits 0..2 = speed` (`0..5`, `7` = LED Off) |
| `0x1D` | 1 B | **Cycle color enable mask:** `(b & 0x7F)` = bits `0..6` for 7 cycle colors; `bit 7` must remain `1` |
| `0x1E` | 1 B | **USB Polling Rate:** `0x00 = 1000 Hz`, `0x01 = 500 Hz`, `0x03 = 250 Hz`, `0x07 = 125 Hz` |
| `0x20..0x31` | 18 B | **Interleaved RGB colors** (`6 x 3 bytes`, R/G/B): **low nibble** = DPI Stage `0..5` color, **high nibble** = Cycle Palette `0..5` color |
| `0x33` | 1 B | **LED mode bit 3:** `bit 7` = `1` for hardware LED modes `8..11` |
| `0x3A` | 1 B | **LED flags & count:** `bit 7` = single color, `bit 6` = symmetry, `bits 4..5` = direction (inverted for Mode 5; `3` = overwrite), `bits 0..3 = 0x0B` (11 LEDs) |
| `0x3E..0x3F` | 2 B | **Cycle Color #7 & Brightness:** `0x3E` high=R7, low=G7; `0x3F` low=B7, `(0x3F >> 4) & 0x07` = `7 - brightness` (`0..7`) |
| `0x44..0x4C` | 9 B | **Profile 1 (`Game I`)** button slots `0..8` |
| `0x50..0x58` | 9 B | **Profile 2 (`Game II`)** button slots `0..8` |
| `0x60..0x68` | 9 B | **Profile 3 (`Game III`)** button slots `0..8` |
| `0x6E..0x79` | 12 B | **Macro end-pointer header:** `u16 end_addr`, `end+8`, `end+16`, `end+24`, plus `0x01 0x71` marker |
| `0x00A0..0x02CF` | 560 B | **Extended Macro / Media Descriptors:** `4 profiles * 14 slots * 10 bytes` |
| `0x0400..0x0F1F` | 2848 B | **Macro Bytecode Storage** (written in 8-byte aligned chunks) |

### Button Slot Mapping & Bit Packing
Physical slot indices (`0..8`) map to GM320 UI buttons:
`1 (Left)=slot 0`, `2 (Right)=slot 2`, `3 (Middle)=slot 1`, `4 (Top front)=slot 7`, `5 (Top rear)=slot 5`, `6 (Side Fire)=slot 8`, `7 (Forward)=slot 4`, `8 (Back)=slot 3`.

Each button byte encodes:
- `0x00`: Disabled
- `bits 0..4`: Base hardware function (`0x20 | base`, e.g. `0x21` Left Click, `0x22` Middle, `0x23` Right, `0x24` Back, `0x25` Forward, `0x26` DPI Loop, `0x27` Show Desktop, `0x28` Double Click, `0x29` Rapid Fire, `0x2B/0x2C` DPI+/DPI-, `0x2D` Macro Run Once, `0x2F` Media Key, `0x34` Profile Loop, `0x35` LED Loop, `0x37..0x3A` Switch Profile 0..3, `0x3E` Macro Toggle, `0x3F` Macro Hold)
- `bit 5`: Enable reaction flash in Button Response mode (`12`)
- `bits 6..7`: Button Response effect (`0` Cycle Breathing, `1` Flowing Water, `2` Comet Streak, `3` Mono Water)

### DPI Step Codes (`5-bit`)
`1=200`, `2=400`, `3=600`, `4=800`, `5=1000`, `6=1200`, `7=1400`, `8=1600`, `9=1800`, `10=2000`, `12=2400`, `13=3200`, `14=4000`, `15=4800`, `16=5600`, `17=6400`, `18=7200`, `19=8000`, `20=8800`, `21=9600`, `22=10400`, `23=11200`, `24=12800`.

---

## 4. Live RAM Lighting (`cmd = 0x13` & `0x14`)

To preview lighting or run host-driven effects (such as Sound Reactive) **without wearing onboard flash**:

1. **Optional Static RGB Slots (`cmd = 0x14`):**  
   Send 6 packets with `slot` in `{0, 2, 4, 6, 8, 10}` (covers all 11 LEDs), using 4-bit inverted RGB (`r4, g4, b4 = 15 - ch/17`):
   ```text
   [0x07, 0x14, (slot << 4) | g4, (r4 << 4) | b4, 0, 0, 0, 0]
   ```
2. **Apply Live Effect (`cmd = 0x13`):**
   ```text
   [0x07, 0x13, 0x80 | mask7, mode_speed, flags_count, 7 - brightness, hi_mode, 0x00]
   ```
   - `mode_speed`:
     - Static (`2`): `0xA0` (with `Byte 2 = 0xFF`)
     - LED Off (`HW 13`): `0xF7`
     - Button Response (`12`): `0x98 | (speed & 0x07)`
     - Other modes (`0..11`): `0x80 | ((mode & 0x07) << 4) | (speed & 0x07)`, with `hi_mode = 0x80` when `mode >= 8` (`0x00` otherwise).
   - `flags_count`: `(single_color << 7) | (symmetry << 6) | ((hw_dir & 0x03) << 4) | 0x0B`

---

## 5. Hardware Event Input Stream (`usage_page = 0xFF00`)

Read input reports (`64` bytes max) from the `0xFF00` interface. Reports starting with `buf[0] == 0x06` carry hardware press/sync events:
- `pressed = (buf[2] & 0x80) == 0`
- `buf[1] == 0xF8` -> Top front (`DPI` button `#4`)
- `buf[1] == 0x03` -> Top rear (`LED` button `#5`)
- `buf[1] in 0xF0..=0xF7` -> Button slot `buf[1] - 0xF0`
- `buf[1] in 0x01..=0x0F` -> Hardware state change (DPI stage / profile / LED changed; trigger flash sync on `0x18`, `0x30`, `0x38`, `0x00`)

---

## 6. Host-Only Settings (Official Software Behavior)

Reverse-engineering `GM320 RGB Setup.exe` confirmed that **Pointer Speed (`DPI_SPEED`, 1–11)** and **Scroll Wheel Lines (`WHEEL_SPEED`, 1–11)** are **never written to mouse flash**; the stock Windows app applies them solely through Windows `SystemParametersInfoW` (`SPI_SETMOUSESPEED = 0x71`, `SPI_SETWHEELSCROLLLINES = 0x69`).
