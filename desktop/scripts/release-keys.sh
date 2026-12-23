#!/bin/bash
# 手動、一次性產生發布用的兩把金鑰。建置流程絕不呼叫此腳本。
#
#   1. 程式碼簽章憑證「ShuoType Code Signing」（自簽）：每一版都用同一張簽，macOS 才會把
#      新舊版認成同一個 App，更新後不必重新授權「輔助使用」與麥克風。
#   2. 更新簽章金鑰：App 內更新下載的檔案要用它簽，App 用內建的公鑰驗證。
#
# 產出只寫到指定資料夾（預設 ~/.shuotype-release，權限 0700），不匯入鑰匙圈、不上傳。
# 公開的兩個值（憑證指紋、更新公鑰）會寫進 src-tauri/tauri.release.conf.json。
#
# 這兩把金鑰遺失就無法再對已安裝的使用者發更新；外流則別人可以冒名發更新。
# 產生後請把整個資料夾備份到密碼管理器，再照最後印出的指令放進 GitHub secrets。
set -euo pipefail
umask 077

if [[ "$(uname -s)" != Darwin ]]; then
  echo "此腳本只適用於 macOS。" >&2
  exit 1
fi

DESKTOP_DIR="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$HOME/.shuotype-release}"
# SHUOTYPE_RELEASE_CONFIG 只給測試這支腳本用（寫到別的設定檔，不動真正的發布設定）。
CONFIG="${SHUOTYPE_RELEASE_CONFIG:-$DESKTOP_DIR/src-tauri/tauri.release.conf.json}"
REPO="livejiaquan/ShuoType"

if [[ -e "$OUT" ]] && [[ -n "$(ls -A "$OUT" 2>/dev/null)" ]]; then
  echo "$OUT 已經有檔案。為了不蓋掉現有金鑰，請換一個資料夾，或先確認舊金鑰已不需要。" >&2
  exit 1
fi
if ! grep -q "_NOT_SET" "$CONFIG"; then
  echo "$CONFIG 已經填過金鑰。換金鑰會讓已安裝的使用者收不到更新、要重新授權，請先讀 docs/RELEASE.md「更換金鑰」。" >&2
  exit 1
fi
mkdir -p "$OUT"
chmod 700 "$OUT"

# --- 1. 程式碼簽章憑證（20 年；憑證換掉等於換身分，所以效期給長） ---
cat > "$OUT/openssl.cnf" <<'CONFIG'
[req]
distinguished_name = subject
x509_extensions = code_signing
prompt = no
[subject]
CN = ShuoType Code Signing
[code_signing]
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
CONFIG
/usr/bin/openssl req -new -newkey rsa:3072 -nodes -x509 -sha256 -days 7300 \
  -config "$OUT/openssl.cnf" -keyout "$OUT/codesign.key.pem" -out "$OUT/codesign.cert.pem" 2>/dev/null
/usr/bin/openssl rand -hex 32 > "$OUT/codesign.password"
/usr/bin/openssl pkcs12 -export -name "ShuoType Code Signing" \
  -inkey "$OUT/codesign.key.pem" -in "$OUT/codesign.cert.pem" \
  -out "$OUT/codesign.p12" -passout "file:$OUT/codesign.password"
rm -f "$OUT/codesign.key.pem" "$OUT/openssl.cnf"
FINGERPRINT="$(/usr/bin/openssl x509 -in "$OUT/codesign.cert.pem" -noout -fingerprint -sha1 | sed 's/.*=//; s/://g')"
printf '%s\n' "$FINGERPRINT" > "$OUT/codesign.sha1"

# --- 2. 更新簽章金鑰 ---
/usr/bin/openssl rand -hex 32 > "$OUT/updater.password"
(cd "$DESKTOP_DIR" && node node_modules/@tauri-apps/cli/tauri.js signer generate \
  --ci -w "$OUT/updater.key" -p "$(cat "$OUT/updater.password")" >/dev/null)
test -s "$OUT/updater.key" && test -s "$OUT/updater.key.pub"

# --- 3. 把公開的兩個值寫進發布設定 ---
FINGERPRINT="$FINGERPRINT" PUBKEY="$(cat "$OUT/updater.key.pub")" CONFIG="$CONFIG" node -e '
  const fs = require("node:fs");
  const config = JSON.parse(fs.readFileSync(process.env.CONFIG, "utf8"));
  config.bundle.macOS.signingIdentity = process.env.FINGERPRINT;
  config.plugins.updater.pubkey = process.env.PUBKEY.trim();
  fs.writeFileSync(process.env.CONFIG, JSON.stringify(config, null, 2) + "\n");
'
chmod 600 "$OUT"/*

cat <<DONE
金鑰已產生在 $OUT
  憑證指紋（SHA-1）：$FINGERPRINT
  已寫入 $CONFIG（這個檔案可以公開，請提交）。

接下來：
  1. 把 $OUT 整個資料夾備份到密碼管理器。
  2. 放進 GitHub secrets（值從檔案讀，不會顯示在畫面上）：
       base64 -i "$OUT/codesign.p12" | gh secret set CODESIGN_CERTIFICATE --repo $REPO
       gh secret set CODESIGN_CERTIFICATE_PASSWORD --repo $REPO < "$OUT/codesign.password"
       gh secret set TAURI_SIGNING_PRIVATE_KEY --repo $REPO < "$OUT/updater.key"
       gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD --repo $REPO < "$OUT/updater.password"
  3. 在 GitHub 的 Actions 頁手動執行 release（試跑），確認簽章與更新檔都正常，再推版本 tag。
DONE
