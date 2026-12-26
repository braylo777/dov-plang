// Runs the test program on a throwaway local validator and compares the .dov split with the Rust split.
// Node 20+, no packages. Build first (from this folder):
//   cargo build --release --manifest-path ../../Cargo.toml && cargo build-sbf --sbf-out-dir target/out
//   node check.mjs target/out/solana_split.so [../../results/solana.json]
// It talks to 127.0.0.1 only. The payer key is new on each run and is never saved. No real money.
import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";

const [so, out] = process.argv.slice(2);
if (!so) throw new Error("usage: node check.mjs PROGRAM.so [OUT.json]");
const PORT = Number(process.env.RPC_PORT || 9290), SPLITS = 100, MODES = [".dov", "rust", "no split"];
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

const ABC = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
const b58 = (b) => { let n = BigInt("0x" + b.toString("hex")), s = ""; for (; n; n /= 58n) s = ABC[Number(n % 58n)] + s; for (const x of b) { if (x) break; s = "1" + s; } return s; };
const unb58 = (s) => { let n = 0n; for (const c of s) n = n * 58n + BigInt(ABC.indexOf(c)); return Buffer.from(n.toString(16).padStart(64, "0"), "hex"); };

const rpc = async (method, ...params) => {
  const r = await fetch(`http://127.0.0.1:${PORT}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }) });
  const j = await r.json();
  if (j.error) throw new Error(method + ": " + j.error.message);
  return j.result;
};
const confirmed = async (sigs) => {
  for (let i = 0; i < 120; i++) {
    const { value } = await rpc("getSignatureStatuses", sigs);
    if (value.every((v) => v && v.confirmationStatus !== "processed")) return;
    await wait(500);
  }
  throw new Error("transactions did not confirm in 60 s");
};

const { publicKey, privateKey } = generateKeyPairSync("ed25519");
const payer = publicKey.export({ type: "spki", format: "der" }).subarray(-32), program = randomBytes(32);

const send = async (blockhash, mode, total, fee) => {
  const data = Buffer.alloc(17);
  data[0] = mode; data.writeBigInt64LE(total, 1); data.writeBigInt64LE(fee, 9);
  // Legacy message: 1 signer, 1 read-only program, 1 instruction without accounts.
  const msg = Buffer.concat([Buffer.from([1, 0, 1, 2]), payer, program, unb58(blockhash), Buffer.from([1, 1, 0, data.length]), data]);
  const tx = Buffer.concat([Buffer.from([1]), sign(null, msg, privateKey), msg]);
  return rpc("sendTransaction", tx.toString("base64"), { encoding: "base64", skipPreflight: true });
};
const metaOf = async (sig) => (await rpc("getTransaction", sig, { commitment: "confirmed", encoding: "json", maxSupportedTransactionVersion: 0 })).meta;
const centsOf = (m) => { const b = Buffer.alloc(8); if (!m.returnData) throw new Error("no return data"); Buffer.from(m.returnData.data[0], "base64").copy(b); return b.readBigInt64LE(); };   // the chain cuts zero bytes at the end

// 100 fixed splits: the example price first, then 99 from SHA-256 of the index.
const split = (i) => { const h = createHash("sha256").update("split " + i).digest(), total = (h.readBigUInt64LE(0) >> 24n) + 2n; return [total, h.readBigUInt64LE(8) % total]; };
const cases = [[1385000n, 29900n], ...Array.from({ length: SPLITS - 1 }, (_, i) => split(i + 1))];
const stats = (v) => { const s = [...v].sort((a, b) => a - b); return { median: (s[SPLITS / 2 - 1] + s[SPLITS / 2]) / 2, min: s[0], max: s[SPLITS - 1] }; };

const node = spawn("solana-test-validator", ["--quiet", "--ledger", mkdtempSync(path.join(tmpdir(), "dov-split-")), "--rpc-port", String(PORT), "--faucet-port", String(PORT + 2),
  "--gossip-port", String(PORT - 60), "--dynamic-port-range", `${PORT - 40}-${PORT - 10}`, "--bind-address", "127.0.0.1", "--bpf-program", b58(program), so], { stdio: "ignore" });
const dead = new Promise((_, no) => { node.once("error", no); node.once("exit", () => no(new Error("the validator stopped"))); });
const main = async () => {
  for (let i = 0; i < 90 && !(await rpc("getSlot", { commitment: "confirmed" }).then((s) => s > 4, () => false)); i++) await wait(1000);
  await confirmed([await rpc("requestAirdrop", b58(payer), 1_000_000_000)]);
  const { value: { blockhash } } = await rpc("getLatestBlockhash", { commitment: "confirmed" });

  const metas = [];
  for (const mode of MODES.keys()) {
    const sigs = [];
    for (const [t, f] of cases) sigs.push(await send(blockhash, mode, t, f));
    await confirmed(sigs);
    metas.push(await Promise.all(sigs.map(metaOf)));
  }
  if (metas.flat().some((m) => m.err)) throw new Error("a good split failed");
  const same = cases.filter(([t, f], i) => centsOf(metas[0][i]) === t - f && centsOf(metas[1][i]) === t - f).length;
  if (same !== SPLITS) throw new Error(`only ${same} of ${SPLITS} splits are equal`);

  const bad = await send(blockhash, 0, 1385000n, 1385001n);
  await confirmed([bad]);
  const m = await metaOf(bad);
  if (!m.err || m.returnData || !m.logMessages.some((l) => l.includes("the fee must be 0 or more"))) throw new Error("the bad fee did not fail in the .dov code");

  const units = MODES.map((_, k) => stats(metas[k].map((x) => x.computeUnitsConsumed)));
  const result = {
    what: "seller_cents of examples/escrow_split.dov in a Solana test program, against the same rule in Rust",
    where: "throwaway local validator; not devnet, not mainnet; the program moves no money",
    command: "node examples/solana-split/check.mjs PROGRAM.so results/solana.json",
    validator: execFileSync("solana-test-validator", ["--version"], { encoding: "utf8" }).trim(),
    splits_equal: `${same} of ${SPLITS}`,
    bad_fee: { total: 1385000, fee: 1385001, transaction: "failed", error: m.err, logs: m.logMessages.map((l) => l.replaceAll(b58(program), "PROGRAM")) },
    compute_units_per_transaction: Object.fromEntries(MODES.map((k, i) => [k, units[i]])),
    compute_units_over_no_split: { ".dov": units[0].median - units[2].median, rust: units[1].median - units[2].median },
  };
  console.log(JSON.stringify(result, null, 2));
  if (out) writeFileSync(out, JSON.stringify(result, null, 2) + "\n");
};
try { await Promise.race([main(), dead]); } finally { dead.catch(() => {}); node.kill("SIGTERM"); }
