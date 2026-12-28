export const css = `:root {
  --bg: #f3f1ec;
  --ink: #121412;
  --soft: #66645d;
  --line: #12141224;
  --code: #e9e6de;
  --red: #c4371c;
  color-scheme: light dark;
}
@media (prefers-color-scheme: dark) {
  :root {
    --bg: #121412;
    --ink: #f3f1ec;
    --soft: #a5a39b;
    --line: #f3f1ec26;
    --code: #1d1f1d;
    --red: #ff7a5c;
  }
}
* {
  box-sizing: border-box;
}
body {
  max-width: 980px;
  margin: 0 auto;
  padding: 20px 16px 64px;
  background: var(--bg);
  color: var(--ink);
  font: 15px/1.45 system-ui, sans-serif;
}
a {
  color: inherit;
}
header,
.filters,
.actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 4px 20px;
}
header {
  padding-bottom: 16px;
  border-bottom: 1px solid var(--line);
}
header form {
  margin-left: auto;
}
header a,
.filters a {
  padding: 6px 0;
  color: var(--soft);
  text-decoration: none;
}
header a[aria-current],
.filters a[aria-current] {
  color: var(--ink);
  box-shadow: 0 2px var(--red);
}
h1 {
  margin: 28px 0 4px;
  font-size: 22px;
  line-height: 1.25;
  overflow-wrap: anywhere;
}
h2 {
  margin: 28px 0 8px;
  font-size: 15px;
}
.filters {
  margin: 12px 0 8px;
}
.soft,
dt {
  color: var(--soft);
}
ul {
  margin: 0;
  padding: 0;
  list-style: none;
}
li {
  border-bottom: 1px solid var(--line);
}
li a {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto;
  gap: 2px 16px;
  padding: 10px 0;
  text-decoration: none;
}
li a > :nth-child(even) {
  justify-self: end;
}
li a:hover b {
  text-decoration: underline;
}
li b {
  overflow: hidden;
  font-weight: 400;
  text-overflow: ellipsis;
  white-space: nowrap;
}
li .new b {
  font-weight: 650;
}
li .soft {
  font-size: 13px;
}
dl {
  display: grid;
  grid-template-columns: max-content minmax(0, 1fr);
  gap: 4px 20px;
  margin: 16px 0;
}
dd {
  margin: 0;
  overflow-wrap: anywhere;
}
pre {
  max-height: 70vh;
  margin: 0;
  padding: 12px 14px;
  overflow: auto;
  border-radius: 4px;
  background: var(--code);
  font: 13px/1.5 ui-monospace, monospace;
}
.words {
  margin: 16px 0;
  font-size: 17px;
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
button,
summary,
input {
  padding: 7px 14px;
  border: 1px solid var(--line);
  border-radius: 4px;
  background: none;
  color: inherit;
  font: inherit;
}
button,
summary {
  cursor: pointer;
}
button:hover,
summary:hover {
  border-color: currentColor;
}
summary {
  list-style: none;
}
details[open] {
  display: flex;
  gap: 8px;
}
.danger {
  border-color: var(--red);
  color: var(--red);
}
.actions,
.actions form {
  display: flex;
  gap: 8px;
}
.actions {
  margin: 20px 0;
}
.login {
  display: grid;
  gap: 12px;
  max-width: 320px;
  margin: 25vh auto 0;
}
`;
