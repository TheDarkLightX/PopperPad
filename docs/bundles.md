# Bundles: moving parts of a pad

A bundle is a directory that holds objects and blobs with a manifest of their
hashes. It is how one pad gives another pad something it can check for itself.

## Export, check, import

```bash
popperpad bundle export --pad ./mine --out ./out --key me.pem <object_ref>
popperpad bundle verify ./out
popperpad bundle import --pad ./theirs --trust-key <public_key_hex> ./out
```

`export` takes the objects you name and everything a reader needs to check them:

- whatever they refer to, directly or through other objects;
- for a claim you name, the evidence for and against it;
- for a bounty, the events that count. An empty pad that imports the bundle then has
  the same history of that bounty.

Exporting a bounty does not send what you know about its claim. The output lists that as
`evidence_left_out`. Evidence that an event names does travel, because it was handed in.
Name the claim as well to send the rest.

`--all` exports the whole pad instead, except market events that do not count. The
output lists those as `events_left_out`. Name one to include it anyway. A bundle has no
order, so in the copy such an event could win over the one that counted in your pad.

Look at what you export before you share it: evidence can hold the output of commands
you ran.

The command prints the `bundle_root`, a hash that fixes the manifest, every object and
every blob. It writes a complete, checked directory or none. If it is killed, a hidden
folder with a name like `.out.x1y2z3` can stay behind.

`verify` checks a directory against its own manifest. That says nothing about who made
it, and signatures are only counted: `import` checks them against the keys you trust.

## What you have to trust

A bundle can say anything, so an import needs something from outside it:

- `--root` is the root you expect, learned from somebody you trust;
- `--trust-key` is the public key of a signer you trust, in hex. `popperpad market
  account --key me.pem` prints it for a key you hold.

You can give both. Every signature on a signed bundle must come from a key you name,
even when you also give its root.

Importing runs nothing. `popperpad prove` and `popperpad refute` on an imported claim
do: they run the commands its author wrote. Read the claim's recipes first.

Importing does not make a claim true. Imported evidence is kept apart until you
trust the verifier that produced it, so `popperpad status` does not count it. Market
events are different: they carry their authors' signatures, and every pad replays
them itself. The output lists imported events that do not count in your pad as
`events_that_do_not_count`.

## IPFS

With an IPFS node such as [Kubo](https://github.com/ipfs/kubo) running:

```bash
popperpad adapter ipfs publish --receipt out.json ./out
popperpad adapter ipfs verify out.json
popperpad adapter ipfs import --pad ./theirs --trust-key <public_key_hex> out.json
```

`publish` adds the bundle to the node, pins it and writes a receipt with its content
id. Hand the receipt to anyone who should fetch it. `--api` names the node's RPC
address, `http://127.0.0.1:5001` by default. Never expose that address to a network:
it gives full control of the node.

- Anything you publish to a node that is connected to the network can be read by
  everyone and cannot be taken back.
- `publish` refuses a directory with any file that is not part of the bundle.
- What a node returns is checked: the bundle must have the root its receipt names,
  and its size is bounded.
- `publish` believes the content id that the node reports. `verify` fetches the bundle
  back and checks it.
- Each request to the node may take ten minutes. `--timeout` changes that, in seconds.
- `verify` asks your node whether the bundle is pinned there. It cannot tell you
  whether anyone else keeps a copy.

## Limits

- A manifest can hold about 14,000 refs (1 MiB). An object that you name counts twice,
  and `--all` names every object, so it ends at about 7,000 of them. A blob can have
  64 MiB, and a bundle 256 MiB in all. A larger export fails and leaves nothing behind.
- Text that looks exactly like the ref of an object in your pad counts as a
  reference to it, wherever it stands.
- A blob's media type is not in a bundle. After an import it is
  `application/octet-stream`.
