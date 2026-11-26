# Installing faster-whisper on Unraid with Nvidia GPU

## 1. Prerequisites — Nvidia driver plugin

In Unraid, go to **Apps** (Community Applications) and install:

- **Nvidia-Driver** (by ich777)

After install, reboot Unraid. Once back up, verify GPU is visible:

```bash
nvidia-smi
```

You should see your GPU listed. If not, the driver didn't load — check the plugin settings.

---

## 2. Add the container in Unraid Docker

Go to **Docker → Add Container** (or use the template search in Community Applications for "faster-whisper").

If no template exists, fill it in manually:

**Basic settings:**

| Field | Value |
|---|---|
| Name | `faster-whisper` |
| Repository | `lscr.io/linuxserver/faster-whisper:latest` |
| Network Type | `Bridge` |

**Port mapping:**

| Container Port | Host Port | Protocol |
|---|---|---|
| `10300` | `10300` | TCP |

**Environment variables:**

| Variable | Value | Notes |
|---|---|---|
| `PUID` | `99` | Unraid's `nobody` UID |
| `PGID` | `100` | Unraid's `users` GID |
| `TZ` | `Europe/Berlin` | your timezone |
| `WHISPER_MODEL` | `large-v3` | or `medium` for less VRAM |
| `WHISPER_BEAM` | `5` | beam search width |
| `WHISPER_LANG` | ` ` | leave empty for auto-detect |
| `NVIDIA_VISIBLE_DEVICES` | `all` | or your GPU UUID |
| `NVIDIA_DRIVER_CAPABILITIES` | `compute,utility` | required for CUDA |

**Volume mapping:**

| Container Path | Host Path | Notes |
|---|---|---|
| `/config` | `/mnt/user/appdata/faster-whisper` | stores downloaded model |

**Runtime / Extra parameters:**

In Unraid's Docker UI there's an **Extra Parameters** field. Add:

```
--runtime=nvidia
```

This is the critical part — without it the container runs on CPU only.

---

## 3. GPU allocation (Unraid 6.12+)

Unraid 6.12+ has a dedicated **GPU allocation** section in the Docker container editor. If you see it:

- Assign your Nvidia GPU to the `faster-whisper` container there instead of using `NVIDIA_VISIBLE_DEVICES` manually.

Older Unraid: the env var + `--runtime=nvidia` is sufficient.

---

## 4. Start the container and watch the logs

First start will take a while — it downloads the model (large-v3 is ~3 GB). Watch the log:

```
Docker → faster-whisper → logs
```

You should eventually see something like:

```
INFO:    Loaded model large-v3
INFO:    Uvicorn running on http://0.0.0.0:10300
```

---

## 5. Test it

From an Unraid terminal (or any machine on the LAN):

```bash
curl -X POST "http://YOUR_UNRAID_IP:10300/asr?task=transcribe&output=json" \
  -F "audio_file=@/path/to/test.ogg"
```

Expected response: `{"text": "...transcribed text..."}`

---

## 6. Wire up the transcribe-bot

The linuxserver image exposes port `10300`, not `9000`. So in your `config.toml`:

```toml
[whisper]
url = "http://YOUR_UNRAID_IP:10300"
```

Or if the bot runs in a Docker container on the same Unraid host (same custom bridge network), use the container name:

```toml
[whisper]
url = "http://faster-whisper:10300"
```

For that to work, both containers must be on the same Docker network. You can create a custom bridge network in Unraid (**Settings → Docker → Add network**) and assign both containers to it.

---

## VRAM requirements

| Model | VRAM |
|---|---|
| `tiny` | ~1 GB |
| `base` | ~1 GB |
| `small` | ~2 GB |
| `medium` | ~5 GB |
| `large-v3` | ~10 GB |

If your GPU has less than 10 GB VRAM, use `medium` — still excellent quality for most speech.
