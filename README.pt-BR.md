# Livra Node Connector

[English](README.md)

Use o seu próprio nó na [Livra Wallet](https://livrawallet.com). O conector fica no computador em que o nó está, conversa com ele localmente e responde ao aplicativo no seu celular.

O aplicativo e o conector trocam as chaves pelo código mostrado no terminal. O servidor da Livra apenas repassa as mensagens criptografadas e não consegue lê-las.

## Instalação

Linux e macOS:

```sh
curl -fsSL https://livrawallet.com/lnc.sh | sh
```

No macOS o script compila o programa, e pergunta antes de instalar o Rust ou o CMake se faltarem. Para compilar também no Linux, use `sh -s compilar`.

Windows:

```sh
curl.exe -o lnc.exe https://livrawallet.com/baixar/lnc-windows-x86_64.exe
```

As somas de verificação estão em [livrawallet.com/baixar/lnc.sha256](https://livrawallet.com/baixar/lnc.sha256).

Pelo código-fonte, com Rust 1.92 ou mais novo e CMake:

```sh
git clone https://github.com/LivraWallet/LNC
cargo install --locked --path LNC/crates/connector
```

## Como conectar

1. Execute `lnc`. Ele procura nós no computador. Também é possível digitar o endereço de um.
2. Na Livra Wallet, abra **Ajustes**, depois **Meu nó**, e aponte a câmera para os quadradinhos do terminal.
3. No celular, escolha quais redes usam este nó e se ele serve somente para consulta ou também para enviar as transações.

O código não é um QR Code, e leitores de QR não o abrem. Ele muda a cada dois minutos e funciona uma única vez.

## Nós

| Moeda | Programa | Endereço comum |
| --- | --- | --- |
| Ethereum | Qualquer nó com JSON-RPC por HTTP (Geth, Nethermind, Erigon, Reth, Besu) | `http://127.0.0.1:8545` |
| Bitcoin | Servidor Electrum (electrs, Fulcrum, ElectrumX) ou Esplora | `127.0.0.1:50001`, `http://127.0.0.1:3000` |
| Litecoin | Servidor Electrum (ElectrumX, electrs para Litecoin) ou Esplora | `127.0.0.1:50001`, `http://127.0.0.1:3000` |
| Monero | `monerod` | `http://127.0.0.1:18081` |

O Bitcoin Core e o Litecoin Core não consultam o histórico de um endereço. Por isso precisam de um servidor Electrum ou Esplora ao lado.

O endereço pode levar usuário e senha, como em `http://usuario:senha@127.0.0.1:8545`.

Para Electrum com TLS, use `ssl://192.168.0.10:50002`. Se o servidor tiver um certificado próprio, o conector mostra a impressão digital SHA-256 para você conferir e, dali em diante, só aceita aquele.

Somente as chamadas de que a carteira precisa chegam ao nó. As demais são recusadas.

## Rede Tor

Escolha **Rede Tor** no conector para que ele só fale com a Livra pela rede Tor. Dá para usar o Tor que vem com o conector ([Arti](https://arti.torproject.org)) ou o do computador, normalmente em `127.0.0.1:9050` ou `127.0.0.1:9150`. Enquanto a opção estiver ativada, não há conexão direta com a Livra, mesmo que o Tor pare de responder.

Nós com endereço `.onion` são sempre acessados pela rede Tor.

## Manter ligado

No Linux com systemd, escolha **Manter ligado em segundo plano** no conector. Nos outros sistemas, inicie `lnc run` junto com o computador.

| Comando | |
| --- | --- |
| `lnc` | abre o conector |
| `lnc run` | mantém a conexão sem a interface |
| `lnc serve` | responde a outro programa com os nós do `serve.json` |
| `lnc --version` | mostra a versão |

As configurações ficam em `~/.config/livra-node-connector` no Linux e no macOS e em `%APPDATA%\Livra Node Connector` no Windows. `LNC_HOME` muda a pasta. O arquivo guarda a chave privada do conector: não compartilhe.

## Atender outro programa

O `lnc serve` responde por HTTP, no formato do Esplora, com os mesmos limites sobre o que chega ao nó. Ele lê o `serve.json` da pasta de configurações:

```json
{
  "listen": "127.0.0.1:8640",
  "token": "SHA-256 do código de acesso, em hexadecimal",
  "nodes": [
    { "chain": "bip122:12a765e31ffd4059bada1e25190f6e98", "software": "electrum", "address": "127.0.0.1:50001" },
    { "chain": "bip122:000000000019d6689c085ae165831e93", "software": "core", "address": "http://usuario:senha@127.0.0.1:8332" },
    { "chain": "monero:mainnet", "software": "monero", "address": "http://127.0.0.1:18081" }
  ]
}
```

Envie o código em `Authorization: Bearer`. Cada rede tem o próprio caminho, como `/litecoin/blocks` e `/monero/get_height`, e `/health` mostra a altura de cada nó. Um nó que ainda está sincronizando não recebe pedidos.

Com `core`, um Bitcoin Core podado informa blocos e taxas e transmite transações. Para consultar um endereço, é preciso um servidor Electrum.

O tráfego não é cifrado: mantenha o `listen` no próprio computador e coloque um túnel ou um proxy com TLS na frente.

O [server/install.sh](server/install.sh) prepara os nós de Litecoin completo, Monero podado e Bitcoin podado com o conector, no Debian ou no Ubuntu. Ele confere a assinatura de cada programa antes de instalar. `livra-nodes ligar` envia o estado da sincronização ao painel administrativo da Livra, e só funciona com um código criado nele.

## Proteção

- O canal usa o protocolo Noise (`Noise_IKpsk2_25519_ChaChaPoly_BLAKE2s`) pela biblioteca [`snow`](https://crates.io/crates/snow).
- O código leva a chave pública do conector e um segredo de uso único. O servidor não recebe nenhum dos dois.
- Depois da conexão, cada celular tem o próprio segredo. Remover um celular no conector encerra o acesso dele na hora.
- O servidor vê que um conector e um celular estão conectados, quando conversam e o volume de dados.
- Um nó que não é seu pode responder saldos falsos. Conecte somente nós em que você confia.

Para relatar um problema de segurança, escreva para maintainer@livrawallet.com.

## Licença

[MIT](LICENSE)
