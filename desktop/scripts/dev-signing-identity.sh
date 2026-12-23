#!/bin/bash
# 手動、一次性建立本機 codesign identity。建置流程絕不呼叫此腳本。
set -euo pipefail
umask 077

if [[ "$(uname -s)" != Darwin ]]; then
  echo "此腳本只適用於 macOS。" >&2
  exit 1
fi

SHUOTYPE_LOGIN_KEYCHAIN="$HOME/Library/Keychains/login.keychain-db"
if [[ ! -f "$SHUOTYPE_LOGIN_KEYCHAIN" ]]; then
  echo "找不到 login keychain；請先在鑰匙圈存取確認登入鑰匙圈。" >&2
  exit 1
fi

if security find-identity -v -p codesigning "$SHUOTYPE_LOGIN_KEYCHAIN" | grep -Eq '"ShuoType Dev"$'; then
  echo "ShuoType Dev 已存在；保留同一張憑證以維持指定需求與 TCC 身分。"
  exit 0
fi
# 未完成信任設定時不自動重建，以免產生第二個同名 identity。
if security find-certificate -c "ShuoType Dev" "$SHUOTYPE_LOGIN_KEYCHAIN" >/dev/null 2>&1; then
  echo "ShuoType Dev 憑證已存在但尚不可用；請在鑰匙圈存取檢查私鑰與程式碼簽章信任。" >&2
  exit 1
fi

SHUOTYPE_SIGNING_TMP="$(mktemp -d "${TMPDIR:-/tmp}/shuotype-dev-signing.XXXXXX")"
trap 'rm -rf "$SHUOTYPE_SIGNING_TMP"' EXIT
cat > "$SHUOTYPE_SIGNING_TMP/openssl.cnf" <<'CONFIG'
[req]
distinguished_name = subject
x509_extensions = code_signing
prompt = no
[subject]
CN = ShuoType Dev
[code_signing]
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,codeSigning
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
CONFIG

/usr/bin/openssl req -new -newkey rsa:3072 -nodes -x509 -sha256 -days 3650 \
  -config "$SHUOTYPE_SIGNING_TMP/openssl.cnf" \
  -keyout "$SHUOTYPE_SIGNING_TMP/key.pem" -out "$SHUOTYPE_SIGNING_TMP/cert.pem"
# 隨機匯出密碼只用於這次暫存 p12；不讀取、不重設 login keychain 密碼。
/usr/bin/openssl rand -hex 32 > "$SHUOTYPE_SIGNING_TMP/password"
/usr/bin/openssl pkcs12 -export -name "ShuoType Dev" \
  -inkey "$SHUOTYPE_SIGNING_TMP/key.pem" -in "$SHUOTYPE_SIGNING_TMP/cert.pem" \
  -out "$SHUOTYPE_SIGNING_TMP/identity.p12" \
  -passout "file:$SHUOTYPE_SIGNING_TMP/password"
security import "$SHUOTYPE_SIGNING_TMP/identity.p12" \
  -k "$SHUOTYPE_LOGIN_KEYCHAIN" -f pkcs12 \
  -P "$(cat "$SHUOTYPE_SIGNING_TMP/password")" -T /usr/bin/codesign
# 只加入使用者層級的 codeSign 信任，不修改 system keychain 或其他用途。
security add-trusted-cert -r trustRoot -p codeSign \
  -k "$SHUOTYPE_LOGIN_KEYCHAIN" "$SHUOTYPE_SIGNING_TMP/cert.pem"
security find-identity -v -p codesigning "$SHUOTYPE_LOGIN_KEYCHAIN" | grep -Eq '"ShuoType Dev"$'
echo "ShuoType Dev 已建立。請保留此憑證與私鑰；不要每次重編都重新建立。"
