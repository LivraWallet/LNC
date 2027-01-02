# Livra Node Connector

[Português](README.pt-BR.md)

Use your own node in [Livra Wallet](https://livrawallet.com). The connector runs on the computer where the node is, talks to it locally and answers the app on your phone.

The app and the connector exchange their keys through the code shown on the terminal. Livra's server only passes the encrypted messages along and cannot read them.

## Install

Linux and macOS:

```sh
curl -fsSL https://livrawallet.com/lnc.sh | sh
```

On macOS the script builds the program, and asks before installing Rust or CMake if they are missing. To build on Linux too, use `sh -s build`.

Windows:

```sh
curl.exe -o lnc.exe https://livrawallet.com/baixar/lnc-windows-x86_64.exe
```

The checksums are at [livrawallet.com/baixar/lnc.sha256](https://livrawallet.com/baixar/lnc.sha256).

From source, with Rust 1.92 or newer and CMake:

```sh
git clone https://github.com/LivraWallet/LNC
cargo install --locked --path LNC/crates/connector
```

## Connect

1. Run `lnc`. It looks for nodes on the computer. You can also type the address of one.
2. In Livra Wallet, open **Settings**, then **My node**, and point the camera at the squares on the terminal.
3. On the phone, choose which networks use this node and whether it only answers queries or also sends your transactions.

The code is not a QR Code, so QR readers do not open it. It changes every two minutes and works once.

## Nodes

| Coin | Software | Usual address |
| --- | --- | --- |
| Ethereum | Any node with JSON-RPC over HTTP (Geth, Nethermind, Erigon, Reth, Besu) | `http://127.0.0.1:8545` |
| Bitcoin | Electrum server (electrs, Fulcrum, ElectrumX) or Esplora | `127.0.0.1:50001`, `http://127.0.0.1:3000` |
| Litecoin | Electrum server (ElectrumX, electrs for Litecoin) or Esplora | `127.0.0.1:50001`, `http://127.0.0.1:3000` |
| Monero | `monerod` | `http://127.0.0.1:18081` |

Bitcoin Core and Litecoin Core do not look up the history of an address, so they need an Electrum server or Esplora next to them.

An address may carry a login, as in `http://user:password@127.0.0.1:8545`.

For Electrum over TLS, use `ssl://192.168.0.10:50002`. If the server has its own certificate, the connector shows the SHA-256 fingerprint for you to check, and from then on accepts only that one.

Only the calls the wallet needs reach the node. Anything else is refused.

## Tor network

Choose **Tor network** in the connector to reach Livra only through Tor. You can use the Tor that comes with the connector ([Arti](https://arti.torproject.org)) or the one on your computer, usually at `127.0.0.1:9050` or `127.0.0.1:9150`. While it is on, there is no direct connection to Livra, even if Tor stops responding.

Nodes with an `.onion` address are always reached through Tor.

## Keep it running

On Linux with systemd, choose **Keep running in the background** in the connector. On other systems, start `lnc run` with the computer.

| Command | |
| --- | --- |
| `lnc` | opens the connector |
| `lnc run` | keeps connected without the interface |
| `lnc serve` | answers another program with the nodes in `serve.json` |
| `lnc --version` | shows the version |

Settings stay in `~/.config/livra-node-connector` on Linux and macOS and in `%APPDATA%\Livra Node Connector` on Windows. `LNC_HOME` changes the folder. The file holds the connector's private key: do not share it.

## Serve another program

`lnc serve` answers over HTTP, in the format of Esplora, with the same limits on what reaches the node. It reads `serve.json` from the settings folder:

```json
{
  "listen": "127.0.0.1:8640",
  "token": "SHA-256 of the access token, in hexadecimal",
  "nodes": [
    { "chain": "bip122:12a765e31ffd4059bada1e25190f6e98", "software": "electrum", "address": "127.0.0.1:50001" },
    { "chain": "bip122:000000000019d6689c085ae165831e93", "software": "core", "address": "http://user:password@127.0.0.1:8332" },
    { "chain": "monero:mainnet", "software": "monero", "address": "http://127.0.0.1:18081" }
  ]
}
```

Send the token in `Authorization: Bearer`. Each network has its own path, such as `/litecoin/blocks` and `/monero/get_height`, and `/health` shows the height of every node. A node that is still synchronizing gets no requests.

With `core`, a pruned Bitcoin Core answers about blocks and fees and broadcasts transactions. Looking up an address needs an Electrum server.

Traffic is not encrypted: keep `listen` on the computer itself and put a tunnel or a TLS proxy in front of it.

[server/install.sh](server/install.sh) sets up full Litecoin, pruned Monero and pruned Bitcoin nodes with the connector on Debian or Ubuntu. It checks the signature of each program before installing it. `livra-nodes ligar` reports the synchronization state to the Livra administration panel and only works with a code created there.

## How it is protected

- The channel uses the Noise protocol (`Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`) through the [`snow`](https://crates.io/crates/snow) library.
- The code carries the connector's public key and a secret used once. The server receives neither.
- After pairing, each phone has its own secret. Removing a phone in the connector ends its access at once.
- The server sees that a connector and a phone are connected, when they talk and how much data passes.
- A node you do not control can answer with false balances. Connect only nodes you trust.

To report a security problem, write to maintainer@livrawallet.com.

## License

[MIT](LICENSE)
