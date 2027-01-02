import { address, pages } from '../plain';

export async function GET() {
  const list = (await pages()).map(({ id, data }) => `- [${data.title}](${address(id)}): ${data.description}`);
  return new Response(`# Blink Code

> An open-source AI coding agent for the terminal. It works with Claude, GPT, Gemini, DeepSeek, Kimi, GLM and local models. Install it with \`npm install -g blinkcode\`.

Everything in one file: https://blink-new.github.io/blinkcode/llms-full.txt

## Documentation

${list.join('\n')}

## More

- [Source code](https://github.com/blink-new/blinkcode): Apache-2.0, written in Rust
- [Changes of each version](https://raw.githubusercontent.com/blink-new/blinkcode/main/CHANGELOG.md)
- [Every setting, as a JSON schema](https://raw.githubusercontent.com/blink-new/blinkcode/main/docs/settings.schema.json)
`);
}
