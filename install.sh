#!/bin/sh
set -eu

SITE="${LNC_SITE:-https://livrawallet.com}"
SOURCE="${LNC_SOURCE:-https://github.com/LivraWallet/LNC/archive/refs/heads/main.tar.gz}"
OLDEST_RUST=92
SPACE=3000000
PLACED=''

case "${LC_ALL:-${LC_MESSAGES:-${LANG:-}}}" in
  pt*) TONGUE=pt ;;
  es*) TONGUE=es ;;
  *) TONGUE=en ;;
esac

pick() {
  case "$TONGUE" in
    pt) printf '%s' "$1" ;;
    es) printf '%s' "$3" ;;
    *) printf '%s' "$2" ;;
  esac
}
say() { printf '%s\n' "$(pick "$1" "$2" "$3")"; }
fail() { say "$1" "$2" "$3" >&2; exit 1; }
has() { command -v "$1" >/dev/null 2>&1; }

fetch() {
  if has curl; then curl -fL --proto-redir '=https' --retry 3 "$3" -o "$2" "$1"
  else wget --tries=3 "$4" -O "$2" "$1"; fi
}
quietly() { fetch "$1" "$2" -sS -q; }

sum() {
  if has sha256sum; then sha256sum "$1" | cut -d ' ' -f 1
  else shasum -a 256 "$1" | cut -d ' ' -f 1; fi
}

as_root() {
  if [ "$(id -u)" = 0 ]; then "$@"
  elif has sudo; then sudo "$@"
  elif has doas; then doas "$@"
  else fail 'Entre como root ou instale o sudo.' 'Sign in as root or install sudo.' 'Ingresa como root o instala sudo.'; fi
}

agree() {
  if [ "${LNC_YES:-}" = 1 ]; then return 0; fi
  (: </dev/tty) 2>/dev/null || fail 'Para continuar sem perguntas, defina LNC_YES=1.' 'Set LNC_YES=1 to continue without questions.' 'Para continuar sin preguntas, define LNC_YES=1.'
  printf '%s %s ' "$1" "$(pick '[S/n]' '[Y/n]' '[S/n]')" >/dev/tty
  read -r reply </dev/tty
  case "$reply" in
    '' | s | S | sim | y | Y | yes | si) return 0 ;;
    *) return 1 ;;
  esac
}

place() {
  mkdir -p "$FOLDER"
  cp "$1" "$FOLDER/lnc.new"
  chmod 755 "$FOLDER/lnc.new"
  "$FOLDER/lnc.new" --version >/dev/null 2>&1 || {
    rm -f "$FOLDER/lnc.new"
    return 1
  }
  mv "$FOLDER/lnc.new" "$FOLDER/lnc"
  PLACED=1
  if [ "$SYSTEM" != linux ] || ! has systemctl; then return 0; fi
  if [ "$(id -u)" = 0 ]; then systemctl try-restart livra-node-connector 2>/dev/null || true
  else systemctl --user try-restart livra-node-connector 2>/dev/null || true; fi
}

download() {
  quietly "$SITE/baixar/lnc.sha256" "$TEMP/sums" 2>/dev/null || return 1
  expected=$(awk -v name="$1" '$2 == name { print $1 }' "$TEMP/sums")
  [ -n "$expected" ] || return 1
  say 'Baixando o Livra Node Connector' 'Downloading Livra Node Connector' 'Descargando Livra Node Connector'
  fetch "$SITE/baixar/$1" "$TEMP/$1" -# --show-progress || fail 'Não foi possível baixar. Tente novamente.' 'Could not download. Try again.' 'No fue posible descargar. Inténtalo de nuevo.'
  [ "$expected" = "$(sum "$TEMP/$1")" ] || fail 'O arquivo chegou incompleto. Tente novamente.' 'The file arrived incomplete. Try again.' 'El archivo llegó incompleto. Inténtalo de nuevo.'
  place "$TEMP/$1"
}

compiler_works() {
  printf 'int main(void) { return 0; }\n' >"$TEMP/check.c"
  for name in cc gcc clang; do
    if has "$name" && "$name" "$TEMP/check.c" -o "$TEMP/check" 2>/dev/null; then return 0; fi
  done
  return 1
}

packages() {
  missing=''
  compiler_works || missing="$missing compiler"
  has cmake || missing="$missing cmake"
  has make || missing="$missing make"
  has perl || missing="$missing perl"
  printf '%s' "${missing# }"
}

install_packages() {
  if [ "$SYSTEM" = macos ]; then
    if ! compiler_works; then
      xcode-select --install 2>/dev/null || true
      fail 'Conclua a instalação das ferramentas da Apple e execute este comando novamente.' 'Finish installing the Apple tools and run this command again.' 'Completa la instalación de las herramientas de Apple y ejecuta este comando de nuevo.'
    fi
    has brew || fail 'Instale o CMake (cmake.org/download) e execute este comando novamente.' 'Install CMake (cmake.org/download) and run this command again.' 'Instala CMake (cmake.org/download) y ejecuta este comando de nuevo.'
    brew install cmake
  elif has apt-get; then
    as_root apt-get update
    as_root env DEBIAN_FRONTEND=noninteractive apt-get install -y build-essential cmake perl
  elif has dnf; then as_root dnf install -y gcc gcc-c++ make cmake perl
  elif has pacman; then as_root pacman -S --needed --noconfirm base-devel cmake perl
  elif has zypper; then as_root zypper --non-interactive install gcc gcc-c++ make cmake perl
  elif has apk; then as_root apk add build-base cmake perl linux-headers
  elif has yum; then as_root yum install -y gcc gcc-c++ make cmake perl
  else fail "Instale estes programas e tente novamente: $1" "Install these programs and try again: $1" "Instala estos programas e inténtalo de nuevo: $1"; fi
}

rust_works() {
  has cargo && has rustc || return 1
  minor=$(rustc --version 2>/dev/null | sed -n 's/^rustc 1\.\([0-9]*\)\..*/\1/p')
  [ -n "$minor" ] && [ "$minor" -ge "$OLDEST_RUST" ]
}

build() {
  missing=$(packages)
  tools="$missing"
  rust_works || tools="${tools:+$tools, }Rust"
  say 'O conector será compilado neste computador. Leva alguns minutos.' 'The connector will be built on this computer. It takes a few minutes.' 'El conector se compilará en este equipo. Tarda unos minutos.'
  if [ -n "$tools" ]; then
    printf '%s: %s\n' "$(pick 'Falta instalar' 'Missing' 'Falta instalar')" "$tools"
    agree "$(pick 'Instalar agora?' 'Install now?' '¿Instalar ahora?')" || exit 1
  fi
  if [ -n "$missing" ]; then
    install_packages "$missing"
    left=$(packages)
    [ -z "$left" ] || fail "Ainda falta instalar: $left" "Still missing: $left" "Todavía falta instalar: $left"
  fi
  free=$(df -Pk "$WORK" | awk 'NR == 2 { print $4 }')
  [ "$free" -ge "$SPACE" ] || fail 'São necessários 3 GB livres para compilar.' 'Building needs 3 GB of free space.' 'Se necesitan 3 GB libres para compilar.'
  if ! rust_works; then
    export CARGO_HOME="$WORK/cargo" RUSTUP_HOME="$WORK/rustup"
    quietly https://sh.rustup.rs "$WORK/rustup.sh" || fail 'Não foi possível baixar o Rust. Tente novamente.' 'Could not download Rust. Try again.' 'No fue posible descargar Rust. Inténtalo de nuevo.'
    sh "$WORK/rustup.sh" -y --quiet --profile minimal --no-modify-path --default-toolchain stable
    PATH="$CARGO_HOME/bin:$PATH"
  fi
  quietly "$SOURCE" "$WORK/source.tar.gz" || fail 'Não foi possível baixar o código. Tente novamente.' 'Could not download the source. Try again.' 'No fue posible descargar el código. Inténtalo de nuevo.'
  mkdir "$WORK/source"
  tar -xzf "$WORK/source.tar.gz" -C "$WORK/source" --strip-components 1
  (cd "$WORK/source" && CARGO_TARGET_DIR="$WORK/target" cargo build --release --locked -p livra-node-connector)
  place "$WORK/target/release/lnc" || fail 'O programa compilado não abriu neste computador.' 'The built program did not open on this computer.' 'El programa compilado no abrió en este equipo.'
}

remove() {
  if [ "$SYSTEM" = linux ] && has systemctl; then
    if [ "$(id -u)" = 0 ]; then systemctl disable --now livra-node-connector 2>/dev/null || true; rm -f /etc/systemd/system/livra-node-connector.service
    else systemctl --user disable --now livra-node-connector 2>/dev/null || true; rm -f "$HOME/.config/systemd/user/livra-node-connector.service"; fi
  fi
  rm -f "$FOLDER/lnc"
  say 'Livra Node Connector removido. As configurações continuam em ~/.config/livra-node-connector.' 'Livra Node Connector removed. The settings are still in ~/.config/livra-node-connector.' 'Livra Node Connector desinstalado. La configuración sigue en ~/.config/livra-node-connector.'
}

main() {
  case "$(uname -s)" in
    Linux) SYSTEM=linux ;;
    Darwin) SYSTEM=macos ;;
    *) fail "No Windows, baixe o programa em $SITE/conector" "On Windows, download the program from $SITE/conector" "En Windows, descarga el programa desde $SITE/conector" ;;
  esac
  case "$(uname -m)" in
    x86_64 | amd64) MACHINE=x86_64 ;;
    aarch64 | arm64) MACHINE=aarch64 ;;
    *) MACHINE=$(uname -m) ;;
  esac
  if [ "$(id -u)" = 0 ]; then FOLDER=/usr/local/bin; else FOLDER="$HOME/.local/bin"; fi
  case "${1:-}" in
    remover | remove | quitar) remove; return ;;
    compilar | build | '') ;;
    *) fail "Opção desconhecida: $1" "Unknown option: $1" "Opción desconocida: $1" ;;
  esac
  has curl || has wget || fail 'Instale o curl ou o wget e tente novamente.' 'Install curl or wget and try again.' 'Instala curl o wget e inténtalo de nuevo.'
  TEMP=$(mktemp -d)
  CACHE="${XDG_CACHE_HOME:-$HOME/.cache}"
  mkdir -p "$CACHE"
  WORK=$(mktemp -d "$CACHE/lnc.XXXXXX")
  trap 'rm -rf "$TEMP" "$WORK"' EXIT
  trap 'exit 1' HUP INT TERM
  if [ -z "${1:-}" ]; then download "lnc-$SYSTEM-$MACHINE" || true; fi
  if [ -z "$PLACED" ]; then build; fi
  printf 'Livra Node Connector %s\n' "$("$FOLDER/lnc" --version)"
  case ":$PATH:" in
    *":$FOLDER:"*) COMMAND=lnc ;;
    *) COMMAND="$FOLDER/lnc" ;;
  esac
  printf '%s: %s\n' "$(pick 'Para abrir' 'To open it' 'Para abrirlo')" "$COMMAND"
}

main "$@"
