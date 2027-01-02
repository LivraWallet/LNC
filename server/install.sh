#!/bin/sh
set -eu

LITECOIN=0.21.5.8
FULCRUM=2.1.4
BITCOIN=32.2
MONERO=0.18.5.5
LITECOIN_KEY=D35621D53A1CC6A3456758D03620E9D387E55666
FULCRUM_KEY=D465135F97D0047E18E99DC321810A542031C02C
BITCOIN_KEY=E777299FC265DD04793070EB944D35F9AC3DB76A
MONERO_KEY=81AC591FE9C4B65C5806AFC3F0AF4D462A0BDF92
SITE="${LNC_SITE:-https://livrawallet.com}"
REPORTS="${LIVRA_API:-https://api.livrawallet.com}/v1/machines/report"

PROGRAMS=/opt/livra-nodes
SETTINGS=/etc/livra-nodes
DATA="${NODES_DATA:-$(cat "$SETTINGS/folder" 2>/dev/null || printf /var/lib/livra-nodes)}"
UNITS=/etc/systemd/system
COMMAND=/usr/local/bin/livra-nodes
LISTEN=127.0.0.1:8640
SPACE_LITECOIN=650
SPACE_MONERO=150
SPACE_BITCOIN=60
LEAST_MEMORY=7000

say() { printf '%s\n' "$*"; }
fail() { printf '%s\n' "$*" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }
picked() { case " $NODES " in *" $1 "*) return 0 ;; *) return 1 ;; esac; }
secret() { od -An -N32 -tx1 /dev/urandom | tr -d ' \n'; }
fetch() { curl -fsSL --proto '=https' --retry 3 -o "$2" "$1" || fail "Não foi possível baixar $1"; }

signed() {
  ring=$(mktemp -d "$WORK/gpg.XXXXXX")
  gpg --homedir "$ring" --batch --quiet --import "$2" 2>/dev/null || true
  if [ -n "${5:-}" ]; then gpg --homedir "$ring" --batch --status-fd 1 --verify "$3" "$5" 2>/dev/null >"$WORK/status" || true
  else gpg --homedir "$ring" --batch --status-fd 1 --output "$4" --decrypt "$3" 2>/dev/null >"$WORK/status" || true; fi
  awk -v key="$1" '$2 == "VALIDSIG" && $NF == key { found = 1 } END { exit !found }' "$WORK/status" || fail "A assinatura de ${3##*/} não confere. Nada foi instalado."
}

matches() {
  expected=$(awk -v name="$2" '$2 == name || $2 == "*" name { print $1; exit }' "$1")
  found=$(sha256sum "$WORK/$2" | cut -d ' ' -f 1)
  if [ -z "$expected" ] || [ "$expected" != "$found" ]; then fail "O arquivo $2 não confere. Nada foi instalado."; fi
}

place() { install -m 755 "$1" "$PROGRAMS/bin/$2.new" && mv "$PROGRAMS/bin/$2.new" "$PROGRAMS/bin/$2"; }
current() { [ "$(cat "$PROGRAMS/$1.version" 2>/dev/null)" = "$2" ]; }

get_litecoin() {
  if current litecoin "$LITECOIN"; then return; fi
  say "Baixando o Litecoin Core $LITECOIN"
  base=https://download.litecoin.org/litecoin-$LITECOIN
  file=litecoin-$LITECOIN-x86_64-linux-gnu.tar.gz
  fetch "$base/davidburkett38-key.pgp" "$WORK/litecoin.key"
  fetch "$base/SHA256SUMS.asc" "$WORK/litecoin.asc"
  fetch "$base/linux/$file" "$WORK/$file"
  signed "$LITECOIN_KEY" "$WORK/litecoin.key" "$WORK/litecoin.asc" "$WORK/litecoin.sums"
  matches "$WORK/litecoin.sums" "$file"
  tar -xzf "$WORK/$file" -C "$WORK"
  place "$WORK/litecoin-$LITECOIN/bin/litecoind" litecoind
  place "$WORK/litecoin-$LITECOIN/bin/litecoin-cli" litecoin-cli
  say "$LITECOIN" >"$PROGRAMS/litecoin.version"
}

get_fulcrum() {
  if current fulcrum "$FULCRUM"; then return; fi
  say "Baixando o Fulcrum $FULCRUM"
  base=https://github.com/cculianu/Fulcrum/releases/download/v$FULCRUM
  file=Fulcrum-$FULCRUM-x86_64-linux.tar.gz
  fetch https://raw.githubusercontent.com/Electron-Cash/keys-n-hashes/master/pubkeys/calinkey.txt "$WORK/fulcrum.key"
  fetch "$base/Fulcrum-$FULCRUM-shasums.txt" "$WORK/fulcrum.sums"
  fetch "$base/Fulcrum-$FULCRUM-shasums.txt.asc" "$WORK/fulcrum.asc"
  fetch "$base/$file" "$WORK/$file"
  signed "$FULCRUM_KEY" "$WORK/fulcrum.key" "$WORK/fulcrum.asc" '' "$WORK/fulcrum.sums"
  matches "$WORK/fulcrum.sums" "$file"
  tar -xzf "$WORK/$file" -C "$WORK"
  place "$WORK/Fulcrum-$FULCRUM-x86_64-linux/Fulcrum" fulcrum
  say "$FULCRUM" >"$PROGRAMS/fulcrum.version"
}

get_bitcoin() {
  if current bitcoin "$BITCOIN"; then return; fi
  say "Baixando o Bitcoin Core $BITCOIN"
  base=https://bitcoincore.org/bin/bitcoin-core-$BITCOIN
  file=bitcoin-$BITCOIN-x86_64-linux-gnu.tar.gz
  fetch https://raw.githubusercontent.com/bitcoin-core/guix.sigs/main/builder-keys/fanquake.gpg "$WORK/bitcoin.key"
  fetch "$base/SHA256SUMS" "$WORK/bitcoin.sums"
  fetch "$base/SHA256SUMS.asc" "$WORK/bitcoin.asc"
  fetch "$base/$file" "$WORK/$file"
  signed "$BITCOIN_KEY" "$WORK/bitcoin.key" "$WORK/bitcoin.asc" '' "$WORK/bitcoin.sums"
  matches "$WORK/bitcoin.sums" "$file"
  tar -xzf "$WORK/$file" -C "$WORK"
  place "$WORK/bitcoin-$BITCOIN/bin/bitcoind" bitcoind
  place "$WORK/bitcoin-$BITCOIN/bin/bitcoin-cli" bitcoin-cli
  say "$BITCOIN" >"$PROGRAMS/bitcoin.version"
}

get_monero() {
  if current monero "$MONERO"; then return; fi
  say "Baixando o Monero $MONERO"
  file=monero-linux-x64-v$MONERO.tar.bz2
  fetch https://raw.githubusercontent.com/monero-project/monero/master/utils/gpg_keys/binaryfate.asc "$WORK/monero.key"
  fetch https://www.getmonero.org/downloads/hashes.txt "$WORK/monero.asc"
  fetch "https://downloads.getmonero.org/cli/$file" "$WORK/$file"
  signed "$MONERO_KEY" "$WORK/monero.key" "$WORK/monero.asc" "$WORK/monero.sums"
  matches "$WORK/monero.sums" "$file"
  mkdir "$WORK/monero"
  tar -xjf "$WORK/$file" -C "$WORK/monero" --strip-components 1
  place "$WORK/monero/monerod" monerod
  say "$MONERO" >"$PROGRAMS/monero.version"
}

get_connector() {
  if [ -n "${LNC_FILE:-}" ]; then place "$LNC_FILE" lnc; return; fi
  say 'Baixando o Livra Node Connector'
  fetch "$SITE/baixar/lnc.sha256" "$WORK/lnc.sums"
  fetch "$SITE/baixar/lnc-linux-x86_64" "$WORK/lnc-linux-x86_64"
  matches "$WORK/lnc.sums" lnc-linux-x86_64
  place "$WORK/lnc-linux-x86_64" lnc
}

person() {
  id "$1" >/dev/null 2>&1 || useradd --system --no-create-home --home-dir "$DATA/$1" --shell /usr/sbin/nologin "$1"
  install -d -m 700 -o "$1" -g "$1" "$DATA/$1"
}

write() {
  install -m 600 -o "$2" -g "$2" /dev/null "$SETTINGS/$1"
  cat >"$SETTINGS/$1"
}

unit() {
  cat >"$UNITS/livra-$1.service" <<END
[Unit]
Description=$2
After=network-online.target
Wants=network-online.target
StartLimitIntervalSec=0

[Service]
User=$3
Group=$3
Environment=LC_ALL=C.UTF-8
Environment=LNC_HOME=$DATA/$3
ExecStart=$4
Restart=always
RestartSec=15
TimeoutStopSec=900
LimitNOFILE=65536
ReadWritePaths=$DATA/$3
NoNewPrivileges=true
CapabilityBoundingSet=
ProtectSystem=strict
ProtectHome=true
ProtectClock=true
ProtectHostname=true
ProtectControlGroups=true
ProtectKernelLogs=true
ProtectKernelModules=true
ProtectKernelTunables=true
PrivateTmp=true
PrivateDevices=true
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX AF_NETLINK
RestrictNamespaces=true
RestrictRealtime=true
RestrictSUIDSGID=true
LockPersonality=true
SystemCallArchitectures=native

[Install]
WantedBy=multi-user.target
END
}

add() { LIST="${LIST:+$LIST,}{\"chain\":\"$1\",\"software\":\"$2\",\"address\":\"$3\"}"; }

set_litecoin() {
  person livra-litecoin
  person livra-fulcrum
  password=$(secret)
  write litecoin.conf livra-litecoin <<END
datadir=$DATA/livra-litecoin
server=1
txindex=1
disablewallet=1
dbcache=$CACHE
maxuploadtarget=5000
listenonion=0
rpcbind=127.0.0.1
rpcallowip=127.0.0.1
rpcport=9332
rpcuser=livra
rpcpassword=$password
rpcworkqueue=256
rpcthreads=8
zmqpubhashblock=tcp://127.0.0.1:28332
printtoconsole=1
nodebuglogfile=1
END
  write fulcrum.conf livra-fulcrum <<END
datadir = $DATA/livra-fulcrum
bitcoind = 127.0.0.1:9332
rpcuser = livra
rpcpassword = $password
tcp = 127.0.0.1:50001
peering = false
announce = false
db_mem = $CACHE
END
  unit litecoin 'Litecoin Core' livra-litecoin "$PROGRAMS/bin/litecoind -conf=$SETTINGS/litecoin.conf"
  unit fulcrum Fulcrum livra-fulcrum "$PROGRAMS/bin/fulcrum $SETTINGS/fulcrum.conf"
  add bip122:12a765e31ffd4059bada1e25190f6e98 electrum 127.0.0.1:50001
}

set_bitcoin() {
  person livra-bitcoin
  password=$(secret)
  write bitcoin.conf livra-bitcoin <<END
datadir=$DATA/livra-bitcoin
server=1
prune=25000
disablewallet=1
dbcache=$CACHE
maxuploadtarget=5000
listenonion=0
rpcbind=127.0.0.1
rpcallowip=127.0.0.1
rpcport=8332
rpcuser=livra
rpcpassword=$password
printtoconsole=1
nodebuglogfile=1
END
  unit bitcoin 'Bitcoin Core' livra-bitcoin "$PROGRAMS/bin/bitcoind -conf=$SETTINGS/bitcoin.conf"
  add bip122:000000000019d6689c085ae165831e93 core "http://livra:$password@127.0.0.1:8332"
}

set_monero() {
  person livra-monero
  write monero.conf livra-monero <<END
data-dir=$DATA/livra-monero
log-file=/dev/null
max-log-file-size=0
prune-blockchain=1
sync-pruned-blocks=1
rpc-bind-ip=127.0.0.1
rpc-bind-port=18081
no-igd=1
no-zmq=1
check-updates=disabled
out-peers=24
in-peers=48
limit-rate-up=4096
END
  unit monero Monero livra-monero "$PROGRAMS/bin/monerod --config-file $SETTINGS/monero.conf --non-interactive"
  add monero:mainnet monero http://127.0.0.1:18081
}

set_connector() {
  person livra-connector
  if [ ! -s "$SETTINGS/token" ]; then secret | write token root; fi
  sum=$(sha256sum "$SETTINGS/token" | cut -d ' ' -f 1)
  plan="$DATA/livra-connector/serve.json"
  install -m 600 -o livra-connector -g livra-connector /dev/null "$plan"
  printf '{"listen":"%s","token":"%s","nodes":[%s]}\n' "$LISTEN" "$sum" "$LIST" >"$plan"
  unit connector 'Livra Node Connector' livra-connector "$PROGRAMS/bin/lnc serve"
}

services() {
  for name in litecoin fulcrum bitcoin monero connector tunnel; do
    if [ -f "$UNITS/livra-$name.service" ]; then printf 'livra-%s ' "$name"; fi
  done
}

root() { [ "$(id -u)" = 0 ] || fail 'Execute como root.'; }

check() {
  [ "$(uname -s)-$(uname -m)" = Linux-x86_64 ] || fail 'Este instalador funciona em Linux x86_64.'
  has systemctl || fail 'Este instalador precisa do systemd.'
  has apt-get || fail 'Este instalador funciona no Debian e no Ubuntu.'
  MEMORY=$(awk '/^MemTotal/ { print int($2 / 1024) }' /proc/meminfo)
  [ "$MEMORY" -ge "$LEAST_MEMORY" ] || fail "São necessários 8 GB de memória. Esta máquina tem $MEMORY MB."
  need=0
  for name in $NODES; do
    case "$name" in
      litecoin) part=$SPACE_LITECOIN ;;
      monero) part=$SPACE_MONERO ;;
      bitcoin) part=$SPACE_BITCOIN ;;
      *) fail "Rede desconhecida: $name" ;;
    esac
    if [ ! -f "$SETTINGS/$name.conf" ]; then need=$((need + part)); fi
  done
  mkdir -p "$DATA"
  free=$(df -Pk "$DATA" | awk 'NR == 2 { print int($4 / 1000000) }')
  [ "$free" -ge "$need" ] || fail "São necessários $need GB livres em $DATA. Há $free GB."
  CACHE=$((MEMORY / 8))
  if [ "$CACHE" -gt 4096 ]; then CACHE=4096; fi
}

ports() {
  if [ -n "$(services)" ]; then return; fi
  for port in 9332 9333 50001 8332 8333 18080 18081 8640 28332; do
    if ss -Hltn "sport = :$port" | grep -q .; then fail "A porta $port já está em uso nesta máquina."; fi
  done
}

keep_command() {
  if [ -f "$0" ] && [ "$(readlink -f "$0")" != "$COMMAND" ]; then install -m 755 "$0" "$COMMAND"; fi
}

setup() {
  root
  NODES="$*"
  for name in litecoin monero bitcoin; do
    if [ -f "$UNITS/livra-$name.service" ] && ! picked "$name"; then NODES="$NODES $name"; fi
  done
  NODES="${NODES:-litecoin monero bitcoin}"
  check
  missing=''
  for pair in curl:curl gpg:gnupg bzip2:bzip2 ss:iproute2; do
    if ! has "${pair%%:*}"; then missing="$missing ${pair##*:}"; fi
  done
  if [ -n "$missing" ]; then
    apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq ca-certificates $missing >/dev/null
  fi
  ports
  WORK=$(mktemp -d)
  trap 'rm -rf "${WORK:?}"' EXIT
  trap 'exit 1' HUP INT TERM
  LIST=''
  install -d -m 755 "$PROGRAMS/bin" "$SETTINGS" "$DATA" "$UNITS"
  printf '%s' "$DATA" >"$SETTINGS/folder"
  if picked litecoin; then get_litecoin; get_fulcrum; fi
  if picked bitcoin; then get_bitcoin; fi
  if picked monero; then get_monero; fi
  get_connector
  if picked litecoin; then set_litecoin; fi
  if picked bitcoin; then set_bitcoin; fi
  if picked monero; then set_monero; fi
  set_connector
  keep_command
  systemctl daemon-reload
  for name in $(services); do
    systemctl enable --quiet "$name"
    systemctl restart "$name"
  done
  say 'Instalado. A primeira sincronização leva de horas a alguns dias.'
  say 'Para acompanhar: livra-nodes estado'
}

progress() {
  "$PROGRAMS/bin/$1-cli" "-conf=$SETTINGS/$1.conf" getblockchaininfo 2>/dev/null | tr -d ' ",' | awk -F: -v name="$1" '
    $1 == "blocks" { blocks = $2 }
    $1 == "headers" { headers = $2 }
    $1 == "verificationprogress" { done = $2 }
    END { if (blocks == "") print name ": iniciando"; else printf "%s: bloco %s de %s, %.1f%%\n", name, blocks, headers, done * 100 }'
}

state() {
  root
  printf '%-12s %-12s %s\n' programa estado disco
  for name in $(services); do
    owner=$(sed -n 's/^User=//p' "$UNITS/$name.service")
    printf '%-12s %-12s %s\n' "${name#livra-}" "$(systemctl is-active "$name" || true)" "$(du -sh "$DATA/$owner" 2>/dev/null | cut -f 1)"
  done
  say
  for name in litecoin bitcoin; do
    if [ -f "$UNITS/livra-$name.service" ]; then progress "$name"; fi
  done
  if [ -f "$UNITS/livra-monero.service" ]; then
    { curl -s --max-time 5 http://127.0.0.1:18081/get_info || true; } | tr -d ' ",' | awk -F: '
      $1 == "height" { height = $2 }
      $1 == "target_height" { target = $2 }
      END { if (height == "") print "monero: iniciando"; else if (target + 0 > height + 0) printf "monero: bloco %s de %s\n", height, target; else printf "monero: bloco %s\n", height }'
  fi
  say
  printf 'conector: '
  printf 'header = "authorization: Bearer %s"\n' "$(cat "$SETTINGS/token")" | curl -s --max-time 5 -K - "http://$LISTEN/health" || printf 'iniciando'
  say
}

weigh() {
  SIZES=''
  for name in $(services); do
    owner=$(sed -n 's/^User=//p' "$UNITS/$name.service")
    SIZES="$SIZES ${name#livra-}=$(du -sk "$DATA/$owner" 2>/dev/null | awk '{ size = $1 } END { printf "%.0f", size * 1024 }')"
  done
}

size() { printf '%s' "$SIZES" | tr ' ' '\n' | sed -n "s/^$1=//p"; }

measured() {
  case "$1" in
    litecoin|bitcoin)
      timeout 15 "$PROGRAMS/bin/$1-cli" "-conf=$SETTINGS/$1.conf" getblockchaininfo 2>/dev/null | tr -d ' ",' | awk -F: '
        $1 == "blocks" { blocks = $2 }
        $1 == "headers" { headers = $2 }
        $1 == "verificationprogress" { done = $2 * 1000000 }
        $1 == "initialblockdownload" { first = $2 }
        END {
          if (blocks == "") exit
          if (first == "false") done = 1000000
          if (done > 1000000) done = 1000000
          printf "%.0f %.0f %.0f", blocks, headers, done
        }' ;;
    monero)
      { curl -s --max-time 5 http://127.0.0.1:18081/get_info || true; } | tr -d ' ",' | awk -F: '
        $1 == "height" { height = $2 }
        $1 == "target_height" { target = $2 }
        $1 == "synchronized" { ready = $2 }
        END {
          if (height == "") exit
          if (ready == "true" && target + 0 <= height + 0) printf "%.0f %.0f 1000000", height, height
          else if (target + 0 > height + 0) printf "%.0f %.0f %.0f", height, target, int(height * 1000000 / target)
          else printf "%.0f null null", height
        }' ;;
    fulcrum)
      if ss -Hltn 'sport = :50001' | grep -q .; then printf 'null null 1000000'; return; fi
      journalctl -u livra-fulcrum -n 400 -o cat --no-pager 2>/dev/null | sed -n 's/.*Processed height: \([0-9][0-9]*\), \([0-9.][0-9.]*\)%.*/\1 \2/p' | awk '
        { height = $1; done = $2 * 10000 }
        END { if (height != "") printf "%.0f null %.0f", height, (done > 999999 ? 999999 : done) }' ;;
  esac
}

report() {
  list=''
  for name in $(services); do
    short=${name#livra-}
    status=$(systemctl is-active "$name" 2>/dev/null || true)
    case "$status" in active|activating|deactivating|failed|reloading) ;; *) status=inactive ;; esac
    found=''
    if [ "$status" = active ]; then found=$(measured "$short" || true); fi
    set -- ${found:-null null null}
    list="${list:+$list,}{\"name\":\"$short\",\"state\":\"$status\",\"size\":$(size "$short" | grep . || printf 0),\"height\":$1,\"target\":$2,\"progress\":$3}"
  done
  disk=$(df -Pk "$DATA" | awk 'NR == 2 { printf "{\"free\":%.0f,\"total\":%.0f}", $4 * 1024, $2 * 1024 }')
  memory=$(awk '/^MemTotal/ { total = $2 } /^MemAvailable/ { free = $2 } END { printf "{\"free\":%.0f,\"total\":%.0f}", free * 1024, total * 1024 }' /proc/meminfo)
  printf '{"services":[%s],"disk":%s,"memory":%s,"uptime":%s}' "$list" "$disk" "$memory" "$(cut -d . -f 1 /proc/uptime)"
}

send() { report | curl -sS --max-time 30 -w ' %{http_code}' -K "$1" -H 'content-type: application/json' --data-binary @- "$REPORTS" || true; }

pause() {
  next=$(printf '%s' "$1" | sed -n 's/.*"next": *\([0-9][0-9]*\).*/\1/p')
  if [ "${1##* }" = 200 ] && [ -n "$next" ] && [ "${#next}" -le 3 ] && [ "$next" -ge 5 ]; then printf '%s' "$next"; else printf 60; fi
}

follow() {
  root
  [ -f "$SETTINGS/panel" ] || fail 'Este servidor não está ligado ao painel.'
  weighed=0
  last=200
  while :; do
    now=$(date +%s)
    if [ $((now - weighed)) -ge 60 ]; then
      weigh
      weighed=$now
    fi
    answer=$(send "$SETTINGS/panel")
    status=${answer##* }
    if [ "$status" != "$last" ]; then say "Resposta do painel: ${status:-sem conexão}"; fi
    last=$status
    sleep "$(pause "$answer")"
  done
}

push() {
  root
  [ -f "$SETTINGS/panel" ] || fail 'Este servidor não está ligado ao painel.'
  weigh
  answer=$(send "$SETTINGS/panel")
  answer=${answer##* }
  [ "$answer" = 200 ] || fail "O painel não recebeu o estado. Resposta: $answer"
}

ask_code() {
  printf '%s (ele não aparece na tela): ' "$1" >/dev/tty
  trap 'stty echo </dev/tty' EXIT
  trap 'exit 1' HUP INT TERM
  stty -echo </dev/tty
  read -r code </dev/tty || code=''
  stty echo </dev/tty
  printf '\n' >/dev/tty
  [ -n "$code" ] || fail 'Nenhum código informado.'
}

panel() {
  root
  [ -n "$(services)" ] || fail 'Instale os nós primeiro.'
  ask_code 'Cole o código do painel'
  case "$code" in lvn_*[!A-Za-z0-9_-]*) fail 'Código inválido.' ;; lvn_*) ;; *) fail 'Código inválido.' ;; esac
  printf 'header = "authorization: Bearer %s"\n' "$code" | write panel.new root
  weigh
  answer=$(send "$SETTINGS/panel.new")
  answer=${answer##* }
  if [ "$answer" != 200 ]; then
    rm -f "${SETTINGS:?}/panel.new"
    if [ "$answer" = 401 ]; then fail 'O código não foi aceito. Confira no painel e tente novamente.'; fi
    fail "Não foi possível falar com a Livra. Resposta: $answer"
  fi
  mv "$SETTINGS/panel.new" "$SETTINGS/panel"
  keep_command
  link_panel
  say 'Servidor ligado ao painel. O estado é enviado enquanto a máquina estiver ligada.'
}

refresh() {
  root
  [ "$(readlink -f "$0")" != "$COMMAND" ] || fail 'Baixe o livra-nodes.sh novo e execute: sh livra-nodes.sh atualizar'
  [ -x "$COMMAND" ] || fail 'Instale os nós primeiro.'
  keep_command
  if [ -f "$SETTINGS/panel" ]; then link_panel; fi
  say 'Comando atualizado. Os nós continuaram funcionando.'
}

link_panel() {
  cat >"$UNITS/livra-panel.service" <<END
[Unit]
Description=Estado dos nós para o painel da Livra
After=network-online.target
Wants=network-online.target

[Service]
Environment=LC_ALL=C.UTF-8
ExecStart=$COMMAND acompanhar
Restart=always
RestartSec=30
Nice=10
NoNewPrivileges=true
CapabilityBoundingSet=CAP_DAC_READ_SEARCH
ProtectSystem=strict
ProtectHome=true
ProtectKernelModules=true
ProtectKernelTunables=true
ProtectControlGroups=true
PrivateTmp=true
PrivateDevices=true
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX AF_NETLINK

[Install]
WantedBy=multi-user.target
END
  if [ -f "$UNITS/livra-panel.timer" ]; then
    systemctl disable --now --quiet livra-panel.timer || true
    rm -f "${UNITS:?}/livra-panel.timer"
  fi
  systemctl daemon-reload
  systemctl enable --quiet livra-panel
  systemctl restart livra-panel
}

unlink_panel() {
  for part in livra-panel.timer livra-panel.service; do
    if [ -f "$UNITS/$part" ]; then systemctl disable --now --quiet "$part" || true; fi
  done
  rm -f "${UNITS:?}/livra-panel.timer" "${UNITS:?}/livra-panel.service" "${SETTINGS:?}/panel"
  systemctl daemon-reload
}

tunnel() {
  root
  [ -f "$SETTINGS/token" ] || fail 'Instale os nós primeiro.'
  if ! has cloudflared; then
    install -d -m 755 /usr/share/keyrings
    fetch https://pkg.cloudflare.com/cloudflare-main.gpg /usr/share/keyrings/cloudflare-main.gpg
    say 'deb [signed-by=/usr/share/keyrings/cloudflare-main.gpg] https://pkg.cloudflare.com/cloudflared any main' >/etc/apt/sources.list.d/cloudflared.list
    apt-get update -qq
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq cloudflared >/dev/null
  fi
  ask_code 'Cole o código do túnel'
  person livra-tunnel
  printf '%s' "$code" | write tunnel livra-tunnel
  unit tunnel 'Cloudflare Tunnel' livra-tunnel "$(command -v cloudflared) tunnel --no-autoupdate run --token-file $SETTINGS/tunnel"
  systemctl daemon-reload
  systemctl enable --quiet livra-tunnel
  systemctl restart livra-tunnel
  say 'Túnel ligado.'
}

remove() {
  root
  for name in $(services); do
    systemctl disable --now --quiet "$name" || true
    rm -f "${UNITS:?}/${name:?}.service"
  done
  unlink_panel
  rm -rf "${PROGRAMS:?}"
  rm -f "${COMMAND:?}"
  say "Programas removidos. Os blocos continuam em $DATA e os ajustes em $SETTINGS."
}

drop() {
  root
  for name in "$@"; do
    case "$name" in litecoin|monero|bitcoin) ;; *) fail "Rede desconhecida: $name" ;; esac
    [ -f "$UNITS/livra-$name.service" ] || fail "Esta máquina não tem a rede $name."
  done
  left=''
  for name in litecoin monero bitcoin; do
    case " $* " in *" $name "*) continue ;; esac
    if [ -f "$UNITS/livra-$name.service" ]; then left="$left $name"; fi
  done
  [ -n "$left" ] || fail 'Nenhuma rede ficaria nesta máquina. Para retirar tudo: livra-nodes remover'
  gone=''
  for name in "$@"; do
    parts=$name
    if [ "$name" = litecoin ]; then parts='fulcrum litecoin'; fi
    for part in $parts; do
      systemctl disable --now --quiet "livra-$part" || true
      rm -f "${UNITS:?}/livra-${part:?}.service" "${SETTINGS:?}/${part:?}.conf"
      gone="$gone $DATA/livra-$part"
    done
  done
  setup $left
  say "Rede retirada. Os blocos dela continuam em:$gone"
}

main() {
  case "${1:-instalar}" in
    instalar) if [ "$#" != 0 ]; then shift; fi; setup "$@" ;;
    estado) state ;;
    registro) exec journalctl -f -n 50 -u 'livra-*' ;;
    ligar) panel ;;
    desligar) root; unlink_panel; say 'Servidor desligado do painel.' ;;
    enviar) push ;;
    acompanhar) follow ;;
    atualizar) refresh ;;
    tunel) tunnel ;;
    remover) shift; if [ "$#" = 0 ]; then remove; else drop "$@"; fi ;;
    *)
      say 'livra-nodes instalar [litecoin] [monero] [bitcoin]'
      say 'livra-nodes estado | registro | ligar | desligar | atualizar | tunel'
      say 'livra-nodes remover [litecoin] [monero] [bitcoin]'
      ;;
  esac
}

main "$@"
