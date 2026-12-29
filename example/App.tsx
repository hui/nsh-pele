import { colorScheme, mount, Scroll, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Window } from "nsh/desktop";
import { darkTheme, lightTheme, Mermaid } from "nsh-pele";
import { examples } from "./examples";

type Mode = "auto" | "light" | "dark";
const MODES: Mode[] = ["auto", "light", "dark"];

function Chip(props: { label: string; selected: boolean; onPress: () => void; fg: string; border: string; accent: string }) {
  return (
    <View
      role="button"
      onPress={props.onPress}
      style={{
        paddingHorizontal: 12,
        paddingVertical: 6,
        borderRadius: 999,
        borderWidth: 1,
        borderColor: props.selected ? props.accent : props.border,
        backgroundColor: props.selected ? props.accent : "transparent",
      }}
    >
      <Text style={{ fontSize: 13, color: props.selected ? "#ffffff" : props.fg }}>{props.label}</Text>
    </View>
  );
}

function App() {
  const picked = signal(0);
  const source = signal(examples[0].source);
  const mode = signal<Mode>("auto");
  const pressed = signal("");
  const theme = () => ((mode() === "auto" ? colorScheme() : mode()) === "dark" ? darkTheme : lightTheme);

  return (
    <View
      style={{
        flex: 1,
        backgroundColor: theme().bg,
        paddingTop: "calc(env(safe-area-inset-top) + 16px)",
        paddingBottom: "env(safe-area-inset-bottom)",
      }}
    >
      <View style={{ paddingHorizontal: 16, gap: 12 }}>
        <View style={{ flexDirection: "row", alignItems: "center", justifyContent: "space-between" }}>
          <Text style={{ fontSize: 22, fontWeight: "700", color: theme().fg }}>Pele</Text>
          <View style={{ flexDirection: "row", gap: 6 }}>
            <Each of={MODES}>
              {(m) => (
                <Chip label={m()} selected={mode() === m()} onPress={() => mode.set(m())} fg={theme().fg} border={theme().border} accent={theme().accent} />
              )}
            </Each>
          </View>
        </View>
        <Scroll horizontal scrollbar={false}>
          <View style={{ flexDirection: "row", gap: 6 }}>
            <Each of={examples}>
              {(example, index) => (
                <Chip
                  label={example().name}
                  selected={picked() === index()}
                  onPress={() => {
                    picked.set(index());
                    source.set(example().source);
                    pressed.set("");
                  }}
                  fg={theme().fg}
                  border={theme().border}
                  accent={theme().accent}
                />
              )}
            </Each>
          </View>
        </Scroll>
        <Input
          testID="source"
          multiline
          value={source()}
          onChange={(e) => source.set(e.value)}
          autoCapitalize="none"
          autoCorrect={false}
          style={{
            height: 150,
            padding: 10,
            borderRadius: 8,
            borderWidth: 1,
            borderColor: theme().border,
            backgroundColor: theme().surface,
            color: theme().fg,
            fontFamily: "monospace",
            fontSize: 13,
          }}
        />
      </View>
      <Mermaid testID="diagram" zoom source={source()} theme={theme()} onLink={(link) => pressed.set(link.href)} style={{ flex: 1, padding: 16 }} />
      <Text testID="pressed" style={{ fontSize: 13, color: theme().muted, textAlign: "center" }}>
        {pressed()}
      </Text>
    </View>
  );
}

mount(() => <Window id="main">{App}</Window>);
