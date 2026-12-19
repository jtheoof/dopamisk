// ==UserScript==
// @name         Dopamisk: {name}
// @namespace    https://github.com/jtheoof/dopamisk
// @version      1.0
// @description  Sends the tables of this page to Dopamisk, on this computer only.
{matches}
// @grant        GM_xmlhttpRequest
// @grant        GM.xmlHttpRequest
// @connect      127.0.0.1
// @run-at       document-idle
// @noframes
// ==/UserScript==

// Made by Dopamisk for this page. It reads the text in the page's tables
// and sends it to Dopamisk. It doesn't read anything else, not who is logged
// in, and it never clicks or changes anything. The key below only lets it
// send sites to Dopamisk. Pause or remove the source there to stop it.
(() => {
  'use strict';
  const PAGE = {page};
  const SEND_TO = {send_to};
  const KEY = {key};

  const ROWS = 5000, COLUMNS = 30, TABLES = 20, LONGEST = 400, SIZE = {size};
  // Seconds.
  const LOOK = 10, WAIT = 15, RETRY = 30, TRIES = 20;
  // Not what the page says, but what one does with it.
  const SKIP = new Set(['BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'FORM', 'SCRIPT', 'STYLE', 'TEMPLATE', 'SVG', 'TABLE']);

  const textOf = (node) => {
    let text = '';
    for (const child of node.childNodes) {
      if (child.nodeType === Node.TEXT_NODE) {
        text += child.data.replace(/\s+/g, ' ');
      } else if (child.nodeType === Node.ELEMENT_NODE && !SKIP.has(child.tagName.toUpperCase())) {
        const { display, visibility } = getComputedStyle(child);
        if (display === 'none' || visibility === 'hidden') continue;
        const inner = child.tagName === 'BR' ? '\n' : textOf(child);
        text += display.startsWith('inline') || display === 'contents' ? inner : `\n${inner}\n`;
      }
    }
    return text;
  };
  const cellText = (cell) =>
    textOf(cell).split('\n').map((line) => line.trim()).filter(Boolean).join('\n').slice(0, LONGEST);

  // A cell over several rows or columns is in each of them.
  const rowsOf = (table) => {
    const rows = [];
    const below = [];
    for (const tr of [...table.rows].slice(0, ROWS)) {
      const row = [];
      const fill = () => {
        while (below[row.length]?.left > 0) {
          below[row.length].left -= 1;
          row.push(below[row.length].text);
        }
      };
      for (const cell of tr.cells) {
        fill();
        const text = cellText(cell);
        for (let n = 0; n < Math.min(cell.colSpan, COLUMNS) && row.length < COLUMNS; n += 1) {
          if (cell.rowSpan > 1) below[row.length] = { left: cell.rowSpan - 1, text };
          row.push(text);
        }
      }
      fill();
      if (row.some(Boolean)) rows.push(row.slice(0, COLUMNS));
    }
    return rows;
  };

  const tables = () => {
    const found = [];
    let size = 0;
    for (const table of document.querySelectorAll('table')) {
      const rows = rowsOf(table);
      size += new Blob([JSON.stringify(rows)]).size;
      if (found.length >= TABLES || size > SIZE) break;
      if (rows.length) found.push(rows);
    }
    return found;
  };

  const request = typeof GM_xmlhttpRequest === 'function' ? GM_xmlhttpRequest : GM.xmlHttpRequest;
  let turn = 0;
  // What was read at `at`. If Dopamisk isn't there, it's tried again for a
  // while, unless there's something newer.
  const send = (read, at) => {
    turn += 1;
    const mine = turn;
    const attempt = (left) => {
      if (mine !== turn || left === 0) return;
      const age = Math.round((Date.now() - at) / 1000);
      const again = () => setTimeout(attempt, RETRY * 1000, left - 1);
      request({
        method: 'POST',
        url: SEND_TO,
        headers: { 'Content-Type': 'application/json', 'X-Dopamisk-Key': KEY },
        data: JSON.stringify({ tables: read, age }),
        anonymous: true,
        timeout: 10000,
        onerror: again,
        ontimeout: again,
      });
    };
    attempt(TRIES);
  };

  // A countdown changes every second, and says nothing new.
  const shapeOf = (read) => JSON.stringify(read).replace(/\d+/g, '#');
  const isPage = () => location.origin + location.pathname === PAGE;

  const started = Date.now();
  let shape = null;
  const look = () => {
    if (!isPage()) return;
    const read = tables();
    // It may still be loading.
    if (shape === null && !read.length && Date.now() - started < WAIT * 1000) {
      setTimeout(look, 1000);
      return;
    }
    const now = shapeOf(read);
    if (now === shape) return;
    shape = now;
    send(read, Date.now());
  };

  let waiting = false;
  const changed = () => {
    if (waiting || shape === null) return;
    waiting = true;
    setTimeout(() => {
      waiting = false;
      look();
    }, LOOK * 1000);
  };
  new MutationObserver(changed).observe(document.documentElement, {
    childList: true,
    characterData: true,
    subtree: true,
  });
  look();
})();
