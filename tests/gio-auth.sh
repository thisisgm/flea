#!/usr/bin/env bash
# Proves trust warnings stop before one redacted password-only GIO exchange.
set -u
. "$(dirname "$0")/../tools/flea-sandbox-guard"
cd "$(dirname "$0")/.." || exit 1

dir="$FIXTURE_ROOT/flea-gio-auth-$$"
cleanup() { sandbox_remove "$dir"; }
trap cleanup EXIT HUP INT TERM
sandbox_make "$dir"
mkdir -p "$dir/bin"

fake_secret='not-a-real-password'
identity_status='unset'
certificate_status='unset'
cat > "$dir/bin/gio" <<'EOS'
#!/bin/sh
# The address always follows "--", so none is ever read as an option.
[ "$#" -eq 3 ] && [ "$1" = mount ] && [ "$2" = -- ] || exit 90
record_answer() {
    IFS= read -r answer || answer=
    printf '%s\n' "$answer" >> "$FAKE_GIO_RECEIVED"
}

# A process list shows argv and environ, so the secret may be in neither.
! tr '\0' '\n' < "/proc/$PPID/cmdline" | grep -Fq -- not-a-real-password || exit 91
! tr '\0' '\n' < /proc/self/environ | grep -Fq -- not-a-real-password || exit 92

case "$FAKE_GIO_FLOW" in
identity)
    printf 'Identity Verification Failed\n[1] Log In Anyway\n[2] Cancel Login\nChoice: '
    record_answer
    printf 'Password: '
    record_answer
    ;;
certificate)
    printf 'Certificate trust warning\nContinue anyway? y/n '
    record_answer
    printf 'Password: '
    record_answer
    ;;
password)
    printf 'Password: '
    record_answer
    printf 'Store password? [never/session/permanent] '
    record_answer
    ;;
smb-domain)
    printf 'Authentication Required\n'
    printf 'Enter password for share "container" on "192.168.4.123":\n'
    printf 'Domain [WORKGROUP]: '
    record_answer
    printf '\nPassword: '
    record_answer
    printf '\nStore password? [never/session/permanent] '
    record_answer
    printf '\n'
    exit 0
    ;;
smb-header-only)
    printf 'Authentication Required\n'
    printf 'Enter password for share "container" on "192.168.4.123":\n'
    printf 'Domain [WORKGROUP]: '
    record_answer
    exit 0
    ;;
smb-domain-crlf)
    printf 'Authentication Required\r\n'
    printf 'Enter password for share "container" on "192.168.4.123":\r\n'
    printf 'Domain [WORKGROUP]'
    sleep 0.1
    printf ': '
    sleep 0.1
    record_answer
    printf '\r\nPassword:'
    sleep 0.1
    printf ' '
    record_answer
    printf '\r\nDone.\r\n'
    exit 0
    ;;
passphrase-for-key)
    printf 'Enter passphrase for key /home/tom/.ssh/id_ed25519: '
    record_answer
    printf '\nKey loaded.\n'
    exit 0
    ;;
no-prompt)
    exit 0
    ;;
refused)
    printf 'Authentication Required\nEnter password for "share":\nPassword: '
    record_answer
    printf '\nAuthentication Required\nEnter password for "share":\nPassword: '
    record_answer
    exit 2
    ;;
refused-key)
    printf 'Enter passphrase for key /home/tom/.ssh/id_ed25519: '
    record_answer
    printf '\nEnter passphrase for key /home/tom/.ssh/id_ed25519: '
    record_answer
    exit 2
    ;;
first-meeting|first-meeting-twice|first-meeting-password)
    # gvfs's own words around what ssh wrote; the first word stands for any translation.
    ask() {
        printf 'Identity Verification Failed\nVerifying the identity of "%s" failed, this happens when you log in to a computer the first time.\n\n' "$FAKE_GIO_HOST"
        printf 'The identity sent by the remote computer is "%s". If you want to be absolutely sure it is safe to continue, contact the system administrator.\n' "$FAKE_GIO_KEY"
        printf '[1] Log In Anyway\n[2] Cancel Login\nChoice: '
        record_answer
    }
    ask
    [ "$answer" = 1 ] || exit 2
    [ "$FAKE_GIO_FLOW" = first-meeting-twice ] && ask
    if [ "$FAKE_GIO_FLOW" = first-meeting-password ]; then
        printf 'Password: '
        record_answer
    fi
    exit 0
    ;;
changed-key)
    printf 'Identity Verification Failed\nThe host key for "%s" differs from the key for the IP address "100.64.0.7". The identity sent is "%s".\n' "$FAKE_GIO_HOST" "$FAKE_GIO_KEY"
    printf '[1] Log In Anyway\n[2] Cancel Login\nChoice: '
    record_answer
    exit 0
    ;;
changed-host)
    printf 'WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! "%s" "%s"\n[1] Log In Anyway\n[2] Cancel Login\nChoice: ' "$FAKE_GIO_HOST" "$FAKE_GIO_KEY"
    record_answer
    exit 0
    ;;
user-password)
    printf 'Authentication Required\nEnter user and password for "nas":\nUser [gm]: '
    record_answer
    printf 'Password: '
    record_answer
    exit 0
    ;;
ask-user)
    printf 'Enter user and password\nUser [gm]: '
    record_answer
    exit 0
    ;;
*) exit 2 ;;
esac
EOS
chmod +x "$dir/bin/gio"

run_helper() {
    local flow=$1 received=$2 output=$3 uri=${4:-sftp://user@example.test/}
    : > "$received"
    printf '%s\n' "$fake_secret" | FAKE_GIO_FLOW="$flow" FAKE_GIO_RECEIVED="$received" \
        FLEA_GIO_AUTH_TIMEOUT=5 PATH="$dir/bin:/usr/bin:/bin" \
        ./tools/flea-gio-auth "$uri" > "$output" 2>&1
}

for flow in identity certificate; do
    received="$dir/$flow.received"
    output="$dir/$flow.output"
    run_helper "$flow" "$received" "$output"
    rc=$?
    case "$flow" in
    identity) identity_status=$rc ;;
    certificate) certificate_status=$rc ;;
    esac
    [[ "$rc" -ne 0 ]] || { printf 'gio-auth: FAIL %s warning accepted\n' "$flow"; exit 1; }
    ! grep -Fq -- "$fake_secret" "$received" \
        || { printf 'gio-auth: FAIL %s warning received password\n' "$flow"; exit 1; }
    [[ ! -s "$output" ]] \
        || { printf 'gio-auth: FAIL %s warning produced output\n' "$flow"; exit 1; }
done

received="$dir/no-prompt.received"
output="$dir/no-prompt.output"
run_helper no-prompt "$received" "$output"
rc=$?
no_prompt_status=$rc
[[ "$rc" -ne 0 ]] || { printf 'gio-auth: FAIL no-prompt child accepted\n'; exit 1; }
[[ ! -s "$received" ]] || { printf 'gio-auth: FAIL no-prompt child received input\n'; exit 1; }
[[ ! -s "$output" ]] || { printf 'gio-auth: FAIL no-prompt helper produced output\n'; exit 1; }

received="$dir/password.received"
output="$dir/password.output"
run_helper password "$received" "$output"
rc=$?
[[ "$rc" -eq 0 ]] || { printf 'gio-auth: FAIL password-only helper=%s\n' "$rc"; exit 1; }
[[ "$(grep -Fxc -- "$fake_secret" "$received")" -eq 1 ]] \
    || { printf 'gio-auth: FAIL password delivery was not exactly once\n'; exit 1; }
[[ "$(sed -n '2p' "$received")" == never ]] \
    || { printf 'gio-auth: FAIL storage response was not never\n'; exit 1; }
[[ ! -s "$output" ]] \
    || { printf 'gio-auth: FAIL password-only helper produced output\n'; exit 1; }

# Issue 98: the header ends in a colon and the old pattern sent the secret to Domain; its default is empty.
received="$dir/smb-domain.received"
output="$dir/smb-domain.output"
run_helper smb-domain "$received" "$output"
rc=$?
[[ "$rc" -eq 0 ]] || { printf 'gio-auth: FAIL smb domain helper=%s\n' "$rc"; exit 1; }
[[ "$(sed -n '1p' "$received")" == "" ]] \
    || { printf 'gio-auth: FAIL domain answer was not its default\n'; exit 1; }
[[ "$(grep -Fxc -- "$fake_secret" "$received")" -eq 1 ]] \
    || { printf 'gio-auth: FAIL smb password delivery was not exactly once\n'; exit 1; }
[[ "$(sed -n '3p' "$received")" == never ]] \
    || { printf 'gio-auth: FAIL smb storage response was not never\n'; exit 1; }
[[ ! -s "$output" ]] \
    || { printf 'gio-auth: FAIL smb domain helper produced output\n'; exit 1; }

# Remember password: only the flag beside an smb address answers permanent, and the secret still goes to its prompt alone.
# Arguments: the status wanted, every answer wanted, then the helper's own arguments.
storage() {
    local want=$1 answers=$2 rc
    shift 2
    received="$dir/storage.received"
    output="$dir/storage.output"
    : > "$received"
    printf '%s\n' "$fake_secret" | FAKE_GIO_FLOW=smb-domain FAKE_GIO_RECEIVED="$received" \
        FLEA_GIO_AUTH_TIMEOUT=5 PATH="$dir/bin:/usr/bin:/bin" \
        ./tools/flea-gio-auth "$@" > "$output" 2>&1
    rc=$?
    if [[ "$rc" -ne "$want" || "$(tr '\n' ',' < "$received")" != "$answers" || -s "$output" ]]; then
        printf 'gio-auth: FAIL storage choice for %s: status %s\n' "$*" "$rc"
        exit 1
    fi
}
storage 0 ",$fake_secret,never," smb://user@host/share
storage 0 ",$fake_secret,permanent," --store-password smb://user@host/share
storage 0 ",$fake_secret,permanent," --store-password SMB://user@host/share
# Every other protocol is refused before gio runs, however the address is dressed, and so is a second option beside it.
for uri in sftp://user@host/ ftp://user@host/ dav://user@host/ davs://user@host/ 'sftp://smb://user@host/' ' smb://user@host/'; do
    storage 0 ",$fake_secret,never," "$uri"
    storage 2 '' --store-password "$uri"
done
storage 2 '' --store-password
storage 2 '' --store-password --tailnet-identity 'nas (100.64.0.7)' smb://user@host/
storage 2 '' --tailnet-identity 'nas (100.64.0.7)' --store-password smb://user@host/
storage 2 '' smb://user@host/ --store-password

# Negative control: with no real password prompt the header must not consume the secret, and it refuses.
received="$dir/smb-header-only.received"
output="$dir/smb-header-only.output"
run_helper smb-header-only "$received" "$output"
smb_header_status=$?
[[ "$smb_header_status" -ne 0 ]] \
    || { printf 'gio-auth: FAIL header-only flow exited 0\n'; exit 1; }
! grep -Fq -- "$fake_secret" "$received" \
    || { printf 'gio-auth: FAIL header consumed the secret\n'; exit 1; }
[[ ! -s "$output" ]] \
    || { printf 'gio-auth: FAIL header-only helper produced output\n'; exit 1; }

# Prompts split across writes with CRLF endings, which is how a tty really delivers them.
received="$dir/smb-domain-crlf.received"
output="$dir/smb-domain-crlf.output"
run_helper smb-domain-crlf "$received" "$output"
rc=$?
[[ "$rc" -eq 0 ]] || { printf 'gio-auth: FAIL crlf helper=%s\n' "$rc"; exit 1; }
[[ "$(sed -n '1p' "$received")" == "" && "$(grep -Fxc -- "$fake_secret" "$received")" -eq 1 ]] \
    || { printf 'gio-auth: FAIL split CRLF prompts were answered wrong\n'; exit 1; }
[[ ! -s "$output" ]] \
    || { printf 'gio-auth: FAIL crlf helper produced output\n'; exit 1; }

# ssh's own encrypted-key prompt keeps its answer: the passphrase support the old pattern carried.
received="$dir/passphrase-for-key.received"
output="$dir/passphrase-for-key.output"
run_helper passphrase-for-key "$received" "$output"
rc=$?
[[ "$rc" -eq 0 ]] || { printf 'gio-auth: FAIL passphrase helper=%s\n' "$rc"; exit 1; }
[[ "$(grep -Fxc -- "$fake_secret" "$received")" -eq 1 ]] \
    || { printf 'gio-auth: FAIL passphrase delivery was not exactly once\n'; exit 1; }
[[ ! -s "$output" ]] \
    || { printf 'gio-auth: FAIL passphrase helper produced output\n'; exit 1; }

# An address with no login: gio offers its own default user, which stands, and the secret answers the password alone.
received="$dir/user-password.received"
output="$dir/user-password.output"
run_helper user-password "$received" "$output" 'sftp://nas.tail.ts.net/'
user_password_status=$?
[[ "$user_password_status" -eq 0 ]] \
    || { printf 'gio-auth: FAIL default user helper=%s\n' "$user_password_status"; exit 1; }
[[ "$(sed -n '1p' "$received")" == "" && "$(sed -n '2p' "$received")" == "$fake_secret" && ! -s "$output" ]] \
    || { printf 'gio-auth: FAIL default user prompt was answered wrong\n'; exit 1; }

# gvfsd-dav asks again only when the server refused the password, so dav and davs name the refusal with 77.
for uri in 'dav://user@example.test/' 'davs://user@example.test/dav' 'DAVS://user@example.test/'; do
    received="$dir/refused.received"
    output="$dir/refused.output"
    run_helper refused "$received" "$output" "$uri"
    refused_status=$?
    [[ "$refused_status" -eq 77 ]] || { printf 'gio-auth: FAIL refused %s helper=%s\n' "$uri" "$refused_status"; exit 1; }
    [[ "$(grep -Fxc -- "$fake_secret" "$received")" -eq 1 ]] \
        || { printf 'gio-auth: FAIL refused %s password delivery was not exactly once\n' "$uri"; exit 1; }
    [[ ! -s "$output" ]] \
        || { printf 'gio-auth: FAIL refused %s helper produced output\n' "$uri"; exit 1; }
done

# Elsewhere a second prompt may be a second factor (sftp) or a second server (smb), so it stays unclassified.
for uri in 'sftp://user@example.test/' 'smb://user@example.test/share' 'ftp://user@example.test/' 'sftp://davs.example.test/dav'; do
    received="$dir/unclassified.received"
    output="$dir/unclassified.output"
    run_helper refused "$received" "$output" "$uri"
    unclassified_status=$?
    [[ "$unclassified_status" -eq 1 ]] \
        || { printf 'gio-auth: FAIL second prompt on %s helper=%s\n' "$uri" "$unclassified_status"; exit 1; }
    [[ "$(grep -Fxc -- "$fake_secret" "$received")" -eq 1 && ! -s "$output" ]] \
        || { printf 'gio-auth: FAIL second prompt on %s was answered or printed\n' "$uri"; exit 1; }
done
received="$dir/refused-key.received"
output="$dir/refused-key.output"
run_helper refused-key "$received" "$output"
refused_key_status=$?
[[ "$refused_key_status" -eq 1 ]] || { printf 'gio-auth: FAIL second key prompt helper=%s\n' "$refused_key_status"; exit 1; }
[[ "$(grep -Fxc -- "$fake_secret" "$received")" -eq 1 && ! -s "$output" ]] \
    || { printf 'gio-auth: FAIL second key prompt was answered or printed\n'; exit 1; }

# A Tailnet mount answers one first-time host key, for its own host at its own Tailscale address, and nothing else.
nas='nas.tail.ts.net (100.64.0.7)'
key='SHA256:abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNO12'
# A closed prompt may leave an empty line, so only what was typed counts. Arguments: flow, the host ssh names, the key it shows, the status wanted, the answers wanted, then the helper's own arguments.
tailnet() {
    local flow=$1 host=$2 shown=$3 want=$4 answers=$5 rc
    shift 5
    received="$dir/tailnet.received"
    output="$dir/tailnet.output"
    : > "$received"
    printf '%s\n' "$fake_secret" | FAKE_GIO_FLOW="$flow" FAKE_GIO_RECEIVED="$received" FAKE_GIO_HOST="$host" \
        FAKE_GIO_KEY="$shown" FLEA_GIO_AUTH_TIMEOUT=5 PATH="$dir/bin:/usr/bin:/bin" \
        ./tools/flea-gio-auth "$@" sftp://nas.tail.ts.net/ > "$output" 2>&1
    rc=$?
    if [[ "$rc" -ne "$want" || "$(tr -d '\n' < "$received")" != "$answers" || -s "$output" ]]; then
        printf 'gio-auth: FAIL tailnet %s for %s: status %s, answered %s\n' "$flow" "$host" "$rc" "$(tr -d '\n' < "$received")"
        exit 1
    fi
}
named=(--tailnet-identity "$nas" --tailnet-identity 'nas.tail.ts.net (fd7a:115c:a1e0::7)')
tailnet first-meeting "$nas" "$key" 0 '1' "${named[@]}"
tailnet first-meeting 'nas.tail.ts.net (fd7a:115c:a1e0::7)' "$key" 0 '1' "${named[@]}"
# The host at any other address, another host at that address, and an answer that shows no key are all refused.
tailnet first-meeting 'nas.tail.ts.net (192.168.1.9)' "$key" 1 '' "${named[@]}"
tailnet first-meeting 'other.tail.ts.net (100.64.0.7)' "$key" 1 '' "${named[@]}"
tailnet first-meeting "$nas" 'unknown' 1 '' "${named[@]}"
# A host whose name only ends in the machine's name is another host, however its own label is joined on.
for evil in "evil-$nas" "evil.$nas" "evil_$nas" "evil$nas" "9$nas"; do
    tailnet first-meeting "$evil" "$key" 1 '' "${named[@]}"
done
east='east.tail.ts.net (100.64.0.7)'
tailnet first-meeting "$east" "$key" 0 '1' --tailnet-identity "$east"
tailnet first-meeting "evil-$east" "$key" 1 '' --tailnet-identity "$east"
# A host may carry one of the refused words in its own name; a changed key is still refused for it.
exchanged='exchanged.tail.ts.net (100.64.0.7)'
tailnet first-meeting "$exchanged" "$key" 0 '1' --tailnet-identity "$exchanged"
tailnet changed-key "$exchanged" "$key" 1 '' --tailnet-identity "$exchanged"
tailnet changed-host "$exchanged" "$key" 1 '' --tailnet-identity "$exchanged"
# A key that changed stays refused even when the text names the host, its address and a key.
tailnet changed-key "$nas" "$key" 1 '' "${named[@]}"
tailnet changed-host "$nas" "$key" 1 '' "${named[@]}"
# One question only, and neither a user nor a password is ever given; 77 says the machine asked for one.
tailnet first-meeting-twice "$nas" "$key" 1 '1' "${named[@]}"
tailnet first-meeting-password "$nas" "$key" 77 '1' "${named[@]}"
tailnet ask-user "$nas" "$key" 77 '' "${named[@]}"
# With no identity named, which is every typed or saved address, the same first meeting is refused.
tailnet first-meeting "$nas" "$key" 1 ''

printf 'gio-auth: tailnet=ok identity=%s certificate=%s no-prompt=%s password=%s smb=ok header=refused crlf=ok passphrase=ok once=ok storage=never store-password=smb-only redaction=ok dav-refused=%s second-prompt=%s second-key=%s\n' \
    "$identity_status" "$certificate_status" "$no_prompt_status" "$rc" "$refused_status" "$unclassified_status" "$refused_key_status"
