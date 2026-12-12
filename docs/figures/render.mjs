// The README figures for Safe Email that are not animations: hero, how it works, and what it helps you solve.
// Everything is HTML and CSS rendered by Playwright, so a change is an edit to the text below and a re-run.
//
//   node docs/figures/render.mjs docs/img
//
// Needs Playwright. In a throwaway folder run `npm i playwright && npx playwright install chromium`, then point
// PLAYWRIGHT_FROM at that folder's package.json: PLAYWRIGHT_FROM=/tmp/pw/package.json node docs/figures/render.mjs docs/img
// To use an installed Google Chrome instead of Playwright's Chromium, also set PLAYWRIGHT_CHANNEL=chrome.
//
// To add an application, add one object to APPLICATIONS (status is one of TESTED, BUILT, NEXT) and re-run.
import { createRequire } from "node:module";
import { resolve } from "node:path";

const require = createRequire(process.env.PLAYWRIGHT_FROM ?? resolve("package.json"));
const { chromium } = require("playwright");
const outDir = resolve(process.argv[2] ?? "docs/img");

const STATUS = {
  TESTED: { colour: "#7fbf8a", note: "an automated test or the demo shows it" },
  BUILT: { colour: "#d77e49", note: "in the code, no test of its own" },
  NEXT: { colour: "#e0b04a", note: "not built yet" },
};

const APPLICATIONS = [
  { title: "Read invoices without opening attachments",
    problem: "Someone opens every invoice PDF on a laptop that is signed in to email and other work accounts.",
    answer: "The watcher fetches the email and a disposable VM reads it. Finance sees supplier, currency and amount in Notion.",
    evidence: "Demo: the PDF becomes V01, USD 12.00, ready for review.", status: "TESTED" },
  { title: "Contain a hostile attachment",
    problem: "A bug in a PDF or archive parser can run an attacker's code wherever the parser runs.",
    answer: "Parsing runs in an offline VM: no network card, no credentials, a read-only disk, 90 s and 256 bytes of output.",
    evidence: "Set in processor.rs. Not tested against a live exploit.", status: "BUILT" },
  { title: "Let only known suppliers through",
    problem: "An email can claim any supplier, any currency and any amount.",
    answer: "A Rust gate outside the VM accepts one frame of up to 64 bytes, with known supplier codes and currencies only.",
    evidence: "Gate tests: allowed frame, byte limit, invalid frames.", status: "TESTED" },
  { title: "Keep the mailbox and Notion keys apart",
    problem: "One service that holds both keys turns a single bug into access to both systems.",
    answer: "The watcher holds only the Gmail grant. The writer holds only the Notion token and reads the queue read-only.",
    evidence: "Test: credentials are scoped to commands.", status: "TESTED" },
  { title: "Use a model without showing it the email",
    problem: "A model that reads an email can be steered by text written inside it.",
    answer: "The optional Ollama classifier sees only supplier, currency and amount, and must answer invoice, other or unsure.",
    evidence: "Test: the classifier receives only gate fields.", status: "TESTED" },
  { title: "Real invoices from your suppliers",
    problem: "Real invoices do not contain a line that says Supplier: V01.",
    answer: "Today the VM reads explicit Supplier, Currency and Amount lines and two supplier codes. Vendor formats come next.",
    evidence: "Needs a parser per vendor format and a test for each.", status: "NEXT" },
];

const css = `
* { box-sizing: border-box; margin: 0; padding: 0; }
body { width: 1200px; background: #080b13; color: #e6e8ec; font-family: "Helvetica Neue", Helvetica, Arial, sans-serif; position: relative; overflow: hidden; }
.mono { font-family: Menlo, monospace; }
.eyebrow { color: #d77e49; font-weight: 700; font-size: 18px; font-family: Menlo, monospace; letter-spacing: 1px; }
h1 { font-size: 44px; letter-spacing: -0.8px; line-height: 1.12; margin-top: 10px; }
h2 { font-size: 36px; letter-spacing: -0.5px; margin-top: 8px; }
.sub { color: #c9ccd3; font-size: 21px; line-height: 1.4; margin-top: 12px; }
.panel { background: #11141c; border: 1px solid #2a2e38; border-radius: 12px; }
.chip { display: inline-block; font-family: Menlo, monospace; font-size: 13px; font-weight: 700; letter-spacing: .8px; padding: 4px 10px; border-radius: 999px; border: 1px solid; }
.glow { position: absolute; width: 520px; height: 520px; border-radius: 50%; background: radial-gradient(circle, rgba(215,126,73,.22), rgba(215,126,73,0) 65%); }
`;

const hero = `<!doctype html><html><head><meta charset="utf-8"><style>${css}
body { height: 400px; padding: 52px 64px; }
.glow { right: -140px; top: -170px; }
.left { width: 700px; position: relative; }
.pills { display: flex; gap: 12px; margin-top: 28px; position: relative; }
.pill { background: #11141c; border: 1px solid #2a2e38; border-radius: 999px; padding: 10px 18px; font-size: 17px; color: #e6e8ec; white-space: nowrap; }
.pill b { color: #d77e49; margin-right: 6px; }
.stat { position: absolute; right: 64px; top: 52px; width: 340px; padding: 22px 26px; }
.stat .big { font-size: 66px; font-weight: 700; color: #d77e49; letter-spacing: -2px; line-height: 1; }
.stat .cap { font-size: 18px; color: #c9ccd3; margin-top: 6px; }
.stat hr { border: 0; border-top: 1px solid #2a2e38; margin: 16px 0; }
.stat .row { display: flex; justify-content: space-between; font-size: 17px; margin-top: 8px; }
.stat .row span:last-child { font-family: Menlo, monospace; color: #7fbf8a; }
</style></head><body><div class="glow"></div>
<div class="left"><div class="eyebrow">SAFE EMAIL</div>
<h1>Read invoice emails without opening them.</h1>
<div class="sub">Each email is read in a disposable VM with no network. Only the supplier, currency and amount reach the finance review in Notion.</div></div>
<div class="pills"><span class="pill"><b>1</b>Read-only Gmail</span><span class="pill"><b>2</b>One offline VM per email</span><span class="pill"><b>3</b>A person verifies each invoice</span></div>
<div class="panel stat"><div class="big">64 bytes</div><div class="cap">the most the VM can pass on for review</div><hr>
<div class="row"><span>Network in the VM</span><span>none</span></div><div class="row"><span>Credentials in the VM</span><span>none</span></div>
<div class="row"><span>Time limit per email</span><span>90 s</span></div><div class="row"><span>Fields sent to Notion</span><span>7</span></div></div>
</body></html>`;

const step = (n, title, line, extra = "", hot = false) => `
<div class="step ${hot ? "hot" : ""}"><div class="n">${n}</div><div class="t">${title}</div><div class="d">${line}</div>${extra}</div>`;
const chips = (...items) => `<div class="chips">${items.map((item) => `<div>${item}</div>`).join("")}</div>`;
const how = `<!doctype html><html><head><meta charset="utf-8"><style>${css}
body { height: 680px; padding: 48px 56px; }
.flow { display: flex; align-items: stretch; margin-top: 30px; }
.step { flex: 1; min-width: 0; background: #11141c; border: 1px solid #2a2e38; border-radius: 12px; padding: 20px 18px; position: relative; }
.step.hot { flex: 1.45; border-color: #d77e49; box-shadow: 0 0 0 1px #d77e49 inset, 0 0 30px rgba(215,126,73,.18); }
.n { width: 34px; height: 34px; border-radius: 50%; background: #d77e49; color: #080b13; font-weight: 700; font-size: 19px; display: flex; align-items: center; justify-content: center; }
.t { font-size: 22px; font-weight: 700; margin-top: 14px; line-height: 1.2; }
.d { font-size: 17px; color: #c9ccd3; margin-top: 8px; line-height: 1.4; }
.arrow { width: 30px; display: flex; align-items: center; justify-content: center; color: #d77e49; font-size: 40px; }
.chips { margin-top: 14px; font-family: Menlo, monospace; font-size: 13px; line-height: 1.7; color: #e6e8ec; }
.chips div { background: #080b13; border: 1px solid #2a2e38; border-radius: 6px; padding: 1px 8px; margin-top: 4px; }
.frame { margin-top: 14px; font-family: Menlo, monospace; font-size: 13px; color: #7fbf8a; background: #080b13; border: 1px solid #2a2e38; border-radius: 6px; padding: 3px 8px; }
.loop { margin-top: 18px; display: flex; align-items: center; gap: 14px; color: #f0716b; font-size: 18px; font-family: Menlo, monospace; }
.loop i { flex: 1; border-top: 2px dashed #f0716b; opacity: .6; }
.band { margin-top: 22px; display: flex; gap: 20px; }
.band .panel { flex: 1; padding: 16px 20px; font-size: 18px; line-height: 1.45; }
.band b { color: #d77e49; }
</style></head><body>
<div class="eyebrow">HOW IT WORKS</div><h2>The email goes in. Only three fields come out.</h2>
<div class="flow">
${step(1, "Watch Gmail", "Read-only access, and only messages whose subject matches your filter.")}<div class="arrow">›</div>
${step(2, "Keep the original", "Saved on this machine, owner-only, deleted when it expires.")}<div class="arrow">›</div>
${step(3, "Read it offline", "One fresh VM per email, discarded when the job ends.", chips("no network card", "no credentials", "read-only disk", "90 s, 768 MiB"), true)}<div class="arrow">›</div>
${step(4, "Check the fields", "A Rust gate outside the VM. Known suppliers and currencies only.", `<div class="frame">v1|V01|USD|1200</div>`)}<div class="arrow">›</div>
${step(5, "Review in Notion", "A Pending row with seven fields. Finance verifies, then decides.")}
</div>
<div class="loop"><span>archive, encrypted PDF, unknown supplier, over 90 s</span><i></i><span>quarantine, no Notion row</span></div>
<div class="band"><div class="panel"><b>Stays on the processing machine:</b> the email, its attachments and the Gmail grant. Notion never sees the sender, subject or body.</div>
<div class="panel"><b>A person decides:</b> a forged invoice can pass every check, so finance confirms each one in the vendor's own portal.</div></div>
</body></html>`;

const tile = (application) => {
  const status = STATUS[application.status];
  return `<div class="tile"><div class="top"><span class="chip" style="color:${status.colour};border-color:${status.colour}">${application.status}</span></div>
<div class="tt">${application.title}</div><div class="lab">THE PROBLEM</div><div class="tx">${application.problem}</div>
<div class="lab">HOW IT HELPS</div><div class="tx">${application.answer}</div><div class="ev" style="border-color:${status.colour}">${application.evidence}</div></div>`;
};
const applications = `<!doctype html><html><head><meta charset="utf-8"><style>${css}
body { padding: 48px 48px 40px; }
.grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 20px; margin-top: 28px; }
.tile { background: #11141c; border: 1px solid #2a2e38; border-radius: 12px; padding: 20px 22px 18px; display: flex; flex-direction: column; }
.tt { font-size: 22px; font-weight: 700; line-height: 1.2; margin-top: 12px; min-height: 54px; }
.lab { font-family: Menlo, monospace; font-size: 11px; letter-spacing: 1.2px; color: #d77e49; margin-top: 12px; }
.tx { font-size: 16px; line-height: 1.42; color: #c9ccd3; margin-top: 4px; }
.ev { margin-top: auto; padding: 4px 0 4px 10px; border-left: 3px solid; font-size: 14px; color: #9aa0ab; line-height: 1.4; }
.tx { margin-bottom: 16px; }
.tx + .lab + .tx { margin-bottom: 18px; }
.legend { display: flex; gap: 22px; margin-top: 22px; font-size: 15px; color: #9aa0ab; align-items: center; }
.legend .chip { margin-right: 8px; }
.not { margin-top: 18px; padding: 14px 20px; font-size: 16px; color: #c9ccd3; }
.not b { color: #e0605a; margin-right: 8px; font-family: Menlo, monospace; letter-spacing: 1px; font-size: 13px; }
</style></head><body>
<div class="eyebrow">APPLICATIONS</div><h2>What it helps you solve</h2>
<div class="sub" style="font-size:19px">Each card says what is proven and what is not.</div>
<div class="grid">${APPLICATIONS.map(tile).join("")}</div>
<div class="legend">${Object.entries(STATUS).map(([key, value]) => `<span><span class="chip" style="color:${value.colour};border-color:${value.colour}">${key}</span>${value.note}</span>`).join("")}</div>
<div class="panel not"><b>NOT FOR</b>spotting a forged invoice on its own · paying anything · HTML-only or scanned-image invoices</div>
</body></html>`;

const browser = await chromium.launch(process.env.PLAYWRIGHT_CHANNEL ? { channel: process.env.PLAYWRIGHT_CHANNEL } : {});
// Chrome can repeat the content when the viewport grows after loading, so a page without a fixed height is
// measured on its own tab first and then rendered once at that height.
const measure = async (html) => {
  const tab = await browser.newPage({ viewport: { width: 1200, height: 800 } });
  await tab.setContent(html);
  const pageHeight = await tab.evaluate(() => document.body.scrollHeight);
  await tab.close();
  return pageHeight;
};
const render = async (html, file, height) => {
  const pageHeight = height ?? (await measure(html));
  const tab = await browser.newPage({ viewport: { width: 1200, height: pageHeight }, deviceScaleFactor: 2 });
  await tab.setContent(html);
  await tab.screenshot({ path: resolve(outDir, file), clip: { x: 0, y: 0, width: 1200, height: pageHeight } });
  await tab.close();
  console.log("wrote", file, `1200x${pageHeight}`);
};
await render(hero, "hero.png", 400);
await render(how, "how-it-works.png", 680);
await render(applications, "applications.png");
await browser.close();
