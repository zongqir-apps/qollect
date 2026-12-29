# Qollect Self-Hosted E2EE Share Relay

Optional Cloudflare Worker + KV relay for sharing clipboard items larger than 450 bytes (or images and files) with **client-side AES-256-GCM encryption** and **10-minute physical auto-expiration**.

Qollect ships with **no default relay URL** so open-source builds never send payloads to any third-party or maintainer domain. Deploy your own private instance below in about 3 minutes.

## Privacy & Security Model

- **Zero-knowledge storage**: The desktop client encrypts payloads locally with a random 256-bit AES-GCM key and 12-byte IV. The Worker only stores ciphertext and IV.
- **Key stays in the URL `#fragment`**: The decryption key is appended after `#` locally (`https://share.example.com/s/<id>#<key>`). Per RFC 3986, fragments are never transmitted in HTTP requests.
- **10-minute TTL**: Every KV entry sets `expirationTtl: 600` and is purged automatically.
- **Private upload auth**: Setting `SHARE_UPLOAD_TOKEN` enforces constant-time `Authorization: Bearer <token>` checks on `POST /api/share`, rejecting anonymous uploads with HTTP 401.

## Self-Hosting Steps

### 1. Install Wrangler and sign in

```bash
npm install -g wrangler
wrangler login
```

### 2. Create a KV namespace

```bash
cd share-worker
wrangler kv namespace create SHARE_KV
```

Copy the returned `id` into `share-worker/wrangler.toml`, replacing `REPLACE_WITH_YOUR_KV_NAMESPACE_ID`.

### 3. Set a private upload token (strongly recommended)

```bash
wrangler secret put SHARE_UPLOAD_TOKEN
```

Use a long random token. Do not expose an unauthenticated relay on a domain you care about.

### 4. Deploy

```bash
wrangler deploy
```

Optionally bind your own custom domain (for example `share.example.com`) under **Workers & Pages -> qollect-share-relay -> Settings -> Domains & Routes**.

## Configure in Qollect

1. Open **Settings -> Integrations -> Self-Hosted E2EE Share Relay**.
2. Enable the toggle and enter your `https://` relay URL (for example `https://share.example.com`).
3. Enter the same `SHARE_UPLOAD_TOKEN` value (optional if your private Worker does not require it).
4. Click **Test Connection**, then **Save Relay**.
