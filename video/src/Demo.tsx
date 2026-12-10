import React from 'react';
import {AbsoluteFill, useCurrentFrame} from 'remotion';
import {DIFF, GENERATE, MATCH, MISMATCH, VERIFY_FAIL} from './data';

const C = {
  bg: '#faf8f3',
  bar: '#ece8dd',
  text: '#26231f',
  muted: '#8a8478',
  accent: '#1d4f9c',
  red: '#b3261e',
  amber: '#9a5b00',
  green: '#2f7d32',
};
const FONT = 'Menlo, "SF Mono", Monaco, "Courier New", monospace';
const SIZE = 29;

// Scene start frames (30 fps).
const T2 = 110; // edit
const T3 = 215; // verify fails
const T4 = 345; // generate + verify passes

const typed = (s: string, frame: number, start: number) =>
  s.slice(0, Math.max(0, Math.min(s.length, Math.floor((frame - start) / 2))));

const Prompt: React.FC<{text: string; cursor: boolean}> = ({text, cursor}) => (
  <div style={{whiteSpace: 'pre'}}>
    <span style={{color: C.green}}>$ </span>
    {text}
    {cursor ? <span style={{background: C.text, color: C.bg}}> </span> : null}
  </div>
);

const Out: React.FC<{color?: string; bold?: boolean; children: React.ReactNode}> = ({color, bold, children}) => (
  <div style={{whiteSpace: 'pre-wrap', color: color ?? C.text, fontWeight: bold ? 700 : 400}}>{children}</div>
);

const Cmd: React.FC<{cmd: string; frame: number; start: number; blink: boolean}> = ({cmd, frame, start, blink}) => {
  const t = typed(cmd, frame, start);
  const done = t.length === cmd.length;
  return <Prompt text={t} cursor={!done || blink} />;
};

export const Demo: React.FC = () => {
  const frame = useCurrentFrame();
  const blink = Math.floor(frame / 15) % 2 === 0;
  const scene = frame >= T4 ? 4 : frame >= T3 ? 3 : frame >= T2 ? 2 : 1;
  const lc = (l: string) => (l.startsWith('+') ? C.green : l.startsWith('-') ? C.red : C.amber);

  return (
    <AbsoluteFill style={{background: C.bg, fontFamily: FONT, fontSize: SIZE, color: C.text}}>
      <div style={{height: 56, background: C.bar, display: 'flex', alignItems: 'center', padding: '0 24px', gap: 10}}>
        {['#e0a39e', '#e6cf93', '#a9cfa3'].map((c) => (
          <div key={c} style={{width: 16, height: 16, borderRadius: 8, background: c}} />
        ))}
        <span style={{marginLeft: 16, fontSize: 22, color: C.muted}}>agent-lock</span>
      </div>
      <div style={{padding: '30px 48px', lineHeight: 1.36}}>
        {scene === 1 ? (
          <>
            <Cmd cmd="agent-lock generate" frame={frame} start={12} blink={blink} />
            <div style={{height: 14}} />
            {frame >= 60 ? <Out>{GENERATE}</Out> : null}
          </>
        ) : null}
        {scene === 2 ? (
          <>
            <Out color={C.muted}>$ sed -i 's/...' src/agents.py   # the model alias, the guardrail</Out>
            <div style={{height: 14}} />
            <Out color={C.muted}>src/agents.py</Out>
            {DIFF.map((d, i) =>
              frame >= T2 + 15 + i * 14 ? (
                <Out key={i} color={d.sign === '+' ? C.green : C.red} bold>
                  {d.sign} {d.text}
                </Out>
              ) : null,
            )}
          </>
        ) : null}
        {scene === 3 ? (
          <>
            <Cmd cmd="agent-lock verify" frame={frame} start={T3 + 6} blink={blink} />
            <div style={{height: 14}} />
            {frame >= T3 + 40 ? (
              <>
                {VERIFY_FAIL.map((l, i) =>
                  frame >= T3 + 40 + i * 8 ? (
                    <Out key={i} color={lc(l)}>
                      {l}
                    </Out>
                  ) : null,
                )}
              </>
            ) : null}
            {frame >= T3 + 75 ? (
              <div style={{marginTop: 14}}>
                <Out>{MISMATCH}</Out>
              </div>
            ) : null}
            {frame >= T3 + 100 ? (
              <div style={{marginTop: 10}}>
                <Out color={C.red} bold>exit 1</Out>
              </div>
            ) : null}
          </>
        ) : null}
        {scene === 4 ? (
          <>
            <Cmd cmd="agent-lock generate" frame={frame} start={T4 + 4} blink={frame < T4 + 50 && blink} />
            {frame >= T4 + 45 ? <Out>{GENERATE}</Out> : null}
            {frame >= T4 + 52 ? (
              <>
                <div style={{height: 14}} />
                <Cmd cmd="agent-lock verify" frame={frame} start={T4 + 52} blink={blink} />
              </>
            ) : null}
            {frame >= T4 + 90 ? <Out color={C.green} bold>{MATCH}</Out> : null}
            {frame >= T4 + 96 ? (
              <div style={{marginTop: 10}}>
                <Out color={C.green} bold>exit 0</Out>
              </div>
            ) : null}
          </>
        ) : null}
      </div>
    </AbsoluteFill>
  );
};
