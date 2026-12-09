// Parcourt la vraie fenêtre de l'application Windows, par le protocole de
// débogage de son moteur d'affichage (WebView2) : écran d'accueil, espace du
// maître du jeu, création d'une campagne par le formulaire, retour à la liste.
// Les captures d'écran sont celles que le moteur produit lui-même.
//
// L'application doit avoir été lancée avec
//   WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<port>
// ou, si elle tourne avec des droits élevés, avec la stratégie de la machine
// équivalente : WebView2 ignore alors la variable (windows-install-smoke.ps1
// s'en charge).
//
// Usage : node windows-window.mjs <port> <dossier de sortie> <nom de campagne>
import fs from 'node:fs';
import path from 'node:path';

const [port, outDir, campaignName] = process.argv.slice(2);
if (!port || !outDir || !campaignName) {
    console.error('Usage : node windows-window.mjs <port> <dossier de sortie> <nom de campagne>');
    process.exit(2);
}
fs.mkdirSync(outDir, { recursive: true });
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

// La fenêtre met un moment à apparaître, surtout au premier lancement.
let page;
let lastState = "le moteur d'affichage n'a jamais répondu";
for (let attempt = 0; attempt < 240 && !page; attempt++) {
    try {
        const targets = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
        page = targets.find((target) => target.type === 'page');
        lastState = `pages annoncées par le moteur d'affichage : ${JSON.stringify(
            targets.map((target) => ({ type: target.type, url: target.url })),
        )}`;
    } catch (error) {
        lastState = `le moteur d'affichage ne répond pas sur le port ${port} (${error.cause?.code ?? error.message})`;
    }
    if (!page) await sleep(500);
}
if (!page) {
    console.error(`La fenêtre de l'application n'est pas apparue : ${lastState}.`);
    process.exit(1);
}

const socket = new WebSocket(page.webSocketDebuggerUrl);
let nextId = 0;
const pending = new Map();
socket.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (message.id && pending.has(message.id)) {
        pending.get(message.id)(message);
        pending.delete(message.id);
    }
};
await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error('Connexion au moteur d’affichage impossible.'));
});

const send = (method, params = {}) =>
    new Promise((resolve) => {
        const id = ++nextId;
        pending.set(id, resolve);
        socket.send(JSON.stringify({ id, method, params }));
    });
const evaluate = async (expression) => {
    const reply = await send('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true });
    if (reply.result?.exceptionDetails) {
        throw new Error(`${expression} : ${JSON.stringify(reply.result.exceptionDetails)}`);
    }
    return reply.result?.result?.value;
};
const screenshot = async (name) => {
    const reply = await send('Page.captureScreenshot', { format: 'png' });
    fs.writeFileSync(path.join(outDir, name), Buffer.from(reply.result.data, 'base64'));
};
const waitFor = async (expression, label) => {
    for (let attempt = 0; attempt < 120; attempt++) {
        if (await evaluate(expression)) return;
        await sleep(250);
    }
    throw new Error(`Attente dépassée : ${label}`);
};
const click = async (selector, label) => {
    await waitFor(`!!document.querySelector(${JSON.stringify(selector)})`, label);
    await evaluate(`document.querySelector(${JSON.stringify(selector)}).click()`);
};
// Remplit un champ comme le fait une saisie : la valeur, puis l'événement
// `input` que l'interface écoute.
const type = (selector, value) =>
    evaluate(`(() => {
        const field = document.querySelector(${JSON.stringify(selector)});
        const kind = field.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
        Object.getOwnPropertyDescriptor(kind, 'value').set.call(field, ${JSON.stringify(value)});
        field.dispatchEvent(new Event('input', { bubbles: true }));
        return field.value;
    })()`);

const report = {};

await waitFor(`!!document.querySelector('.home-doors')`, "écran d'accueil");
await waitFor(`!!document.querySelector('.server-ok')`, 'serveur embarqué connecté');
await waitFor(
    `(() => { const logo = document.querySelector('.home-logo'); return !!logo && logo.complete && logo.naturalWidth > 0; })()`,
    'logo chargé',
);
report.adresse = await evaluate('location.href');
report.titre = await evaluate('document.title');
report.accueil = await evaluate(`[...document.querySelectorAll('.door-title')].map((door) => door.textContent)`);
report.piedDePage = await evaluate(`document.querySelector('.app-footer').innerText`);
report.polices = await evaluate(
    `[...document.fonts].filter((font) => font.status === 'loaded').map((font) => font.family)`,
);
report.moteur = await evaluate('navigator.userAgent');
await screenshot('windows-accueil.png');

await click('a.door-gm', 'porte du maître du jeu');
await waitFor(`location.pathname === '/mj' && !document.querySelector('.loading')`, 'espace du maître du jeu');
await click('.page-header button', 'bouton « Nouvelle campagne »');
await waitFor(`!!document.querySelector('form.form input[name=name]')`, 'formulaire de campagne');
await type('input[name=name]', campaignName);
await type('input[name=universe]', 'Médiéval fantastique');
await type('textarea[name=description]', 'Créée par l’essai de l’installeur.');
await click('form.form button[type=submit]', 'bouton « Créer la campagne »');
await waitFor(
    `location.pathname.startsWith('/mj/campagnes/') && !!document.querySelector('.access-code')`,
    'fiche de la campagne',
);
report.campagne = await evaluate(`({
    adresse: location.pathname,
    titre: document.querySelector('main h1').textContent,
    code: document.querySelector('.access-code').textContent,
})`);
if (report.campagne.titre.trim() !== campaignName) {
    throw new Error(`La fiche affiche « ${report.campagne.titre} » au lieu de « ${campaignName} ».`);
}
await screenshot('windows-campagne.png');

await click('a.back-link', 'retour à la liste');
await waitFor(
    `location.pathname === '/mj' && document.querySelectorAll('.campaign-card').length > 0`,
    'liste des campagnes',
);
report.liste = await evaluate(`[...document.querySelectorAll('.campaign-name')].map((name) => name.textContent)`);
if (!report.liste.some((name) => name.trim() === campaignName)) {
    throw new Error(`La liste n'affiche pas « ${campaignName} » : ${JSON.stringify(report.liste)}`);
}
await screenshot('windows-campagnes.png');

console.log(JSON.stringify(report, null, 2));
socket.close();
