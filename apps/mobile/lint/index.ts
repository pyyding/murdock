import { definePlugin, defineRule, type ESTree } from '@oxlint/plugins';

const onText = (check: (text: string) => string | null) =>
  defineRule({
    meta: { type: 'problem' },
    create(context) {
      const look = (node: ESTree.Node, text: string | null | undefined) => {
        const message = text ? check(text) : null;
        if (message) context.report({ node, message });
      };
      return {
        Literal(node) {
          if (typeof node.value === 'string') look(node, node.value);
        },
        TemplateElement(node) {
          look(node, node.value.cooked);
        },
        JSXText(node) {
          look(node, node.value);
        },
      };
    },
  });

const noBareUse = defineRule({
  meta: { type: 'problem' },
  create: (context) => ({
    CallExpression(node) {
      const to = node.callee;
      if (to.type !== 'MemberExpression' || to.property.type !== 'Identifier' || to.property.name !== 'use') return;
      if (to.object.type === 'Identifier' && to.object.name === 'React') return;
      context.report({
        node: to.property,
        message: "React's compiler does not see `.use()` as a hook and caches the call, which breaks the render. Name it `useSomething()`.",
      });
    },
  }),
});

const pressable = defineRule({
  meta: { type: 'problem' },
  create: (context) => ({
    ImportSpecifier(node) {
      if (node.imported.type === 'Identifier' && node.imported.name === 'onTapGesture')
        context.report({ node, message: 'VoiceOver reads a tap gesture as plain text. Use `Row` or a `Button` with `buttonStyle`.' });
    },
  }),
});

const clearSides = defineRule({
  meta: { type: 'problem' },
  create: (context) => ({
    'ImportDeclaration[source.value="react-native"] > ImportSpecifier[importKind!="type"][imported.name="ScrollView"]'(node: ESTree.ImportSpecifier) {
      if (/\/src\/ui\//.test(context.filename.replaceAll('\\', '/'))) return;
      context.report({ node, message: "Held sideways, the phone's camera covers its words. Use `Scroll`, `Across` or `Zoom` from src/ui/Scroll.tsx." });
    },
  }),
});

const oneWayOut = defineRule({
  meta: { type: 'problem' },
  create: (context) =>
    /\/src\/api\/|\.test\.ts$/.test(context.filename.replaceAll('\\', '/'))
      ? {}
      : {
          Identifier(node) {
            if (node.name !== 'fetch') return;
            context.report({ node, message: 'Read with `useRead` and write with `useWrite`: they keep the press key that stops a retry from posting twice.' });
          },
        },
});

const noBackAfterWait = defineRule({
  meta: { type: 'problem' },
  create: (context) => ({
    'CallExpression[callee.property.name="back"]'(node: ESTree.CallExpression) {
      for (let up = (node as any).parent; up; up = up.parent) {
        if (!/Function/.test(up.type)) continue;
        if (up.async) context.report({ node, message: 'The person may have closed this screen while it waited, and this would close another one. Use `useLeave()`.' });
        return;
      }
    },
  }),
});

const noAssertedReach = defineRule({
  meta: { type: 'problem' },
  create: (context) =>
    context.filename.endsWith('.tsx')
      ? {
          'MemberExpression > TSNonNullExpression.object'(node: ESTree.TSNonNullExpression) {
            if (node.expression.type === 'CallExpression') return;
            for (let up = (node as any).parent; up; up = up.parent) {
              if (!/Function/.test(up.type)) continue;
              if (up.parent?.type === 'VariableDeclarator')
                context.report({ node, message: "React's compiler reads this while drawing, before the function is called, and it throws when there is nothing. Pass the value in, or return early without it." });
              return;
            }
          },
        }
      : {},
});

const filled = defineRule({
  meta: { type: 'problem' },
  create(context) {
    const look = (node: ESTree.Node) => {
      if (/\btones\b/.test(context.sourceCode.getText(node)))
        context.report({ node, message: 'White words cannot be read on this in dark. Fill a button with `c.go`, `c.on`, `c.grave` or `c.ink`.' });
    };
    return {
      'JSXOpeningElement[name.property.name="Button"] > JSXAttribute[name.name="tintColor"]': look,
      'JSXOpeningElement[name.name="Action"] > JSXAttribute[name.name="color"]': look,
      'CallExpression[callee.name="tint"]': look,
    };
  },
});

const alertAndLeave = defineRule({
  meta: { type: 'problem' },
  create: (context) => ({
    'CallExpression[callee.name="leave"]'(node: ESTree.CallExpression) {
      let up = (node as any).parent;
      while (up && !/Function/.test(up.type)) up = up.parent;
      if (up && context.sourceCode.getText(up).includes('Alert.alert('))
        context.report({ node, message: 'A sheet that closes takes its alert with it. Say it in the sheet with `Told`.' });
    },
  }),
});

const oldName = ['git', 'gut'].join('');
const noOldName = defineRule({
  meta: { type: 'problem' },
  create: (context) => ({
    Program(node) {
      if (context.sourceCode.text.toLowerCase().includes(oldName))
        context.report({ node, message: 'The app is Murdock. The old name appears nowhere in apps/mobile.' });
    },
  }),
});

export default definePlugin({
  meta: { name: 'murdock' },
  rules: {
    'no-bare-use': noBareUse,
    'filled-button-colour': filled,
    'no-tap-gesture': pressable,
    'no-bare-scroll': clearSides,
    'no-alert-and-leave': alertAndLeave,
    'no-raw-fetch': oneWayOut,
    'no-old-name': noOldName,
    'no-asserted-reach': noAssertedReach,
    'no-back-after-wait': noBackAfterWait,
    'stack-symbol-means-stack': onText((t) =>
      t.startsWith('square.stack') ? 'The stack symbol means a stack of branches. Take `stackSymbol` from src/ui/stackSymbol.ts for one, and another symbol for anything else.' : null),
    'no-system-ink': onText((t) =>
      t.endsWith('Prominent') ? 'iOS writes white on this button, which cannot be read on our ink in dark. Use `Action`, or set both colours yourself.' : null),
    'no-raw-colour': onText((t) => (/^#[0-9a-f]{3,8}$/i.test(t) ? 'Take the colour from src/ui/theme.ts, where it has both appearances.' : null)),
    'no-em-dash': onText((t) => (t.includes('—') ? 'No em dash in what a person reads. Use a full stop, comma or colon.' : null)),
  },
});
