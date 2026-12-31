import { open, test } from "nsh/test";

test("pressing the center flowchart node reports its label", async () => {
  const app = await open("./App.tsx");
  await app.waitFor("label:Mermaid diagram");
  await app.press("label:Mermaid diagram");
  await app.waitFor("Two-Color sRGB Palette");
});
