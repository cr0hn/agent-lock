import React from 'react';
import {AbsoluteFill, useCurrentFrame} from 'remotion';
import {loadFont} from '@remotion/google-fonts/JetBrainsMono';
import {DIFF, GENERATE, MATCH, MISMATCH, VERIFY_FAIL} from './data';

const {fontFamily} = loadFont('normal', {weights: ['400', '700'], subsets: ['latin']});

const C = {
  bg: '#f3f8fc',
  bar: '#e1edf7',
  text: '#1b2836',
  muted: '#6b8299',
  accent: '#1f6fb2',
  red: '#c0392b',
  amber: '#a66300',
  green: '#2e7d4f',
};
const FONT = `${fontFamily}, Menlo, monospace`;
const SIZE = 24;

// Scene start frames (30 fps).
const T2 = 110; // edit
const T3 = 215; // verify fails
const T4 = 345; // generate + verify passes

const typed = (s: string, frame: number, start: number) =>
  s.slice(0, Math.max(0, Math.min(s.length, Math.floor((frame - start) / 2))));

const Prompt: React.FC<{text: string; cursor: boolean}> = ({text, cursor}) => (
  <div style={{whiteSpace: 'pre'}}>
    <span style={{color: C.accent, fontWeight: 700}}>$ </span>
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
      <div style={{height: 56, background: C.bar, display: 'flex', alignItems: 'center', padding: '0 28px', borderBottom: `3px solid #4DB5FF`}}>
        <div style={{width: 14, height: 14, borderRadius: 3, background: '#4DB5FF', transform: 'rotate(45deg)'}} />
        <span style={{marginLeft: 18, fontSize: 24, fontWeight: 700, color: C.accent}}>ai-lockfile</span>
      </div>
      <div style={{padding: '30px 48px', lineHeight: 1.36}}>
        {scene === 1 ? (
          <>
            <Cmd cmd="ai-lockfile generate" frame={frame} start={12} blink={blink} />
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
            <Cmd cmd="ai-lockfile verify" frame={frame} start={T3 + 6} blink={blink} />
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
            <Cmd cmd="ai-lockfile generate" frame={frame} start={T4 + 4} blink={frame < T4 + 50 && blink} />
            {frame >= T4 + 45 ? <Out>{GENERATE}</Out> : null}
            {frame >= T4 + 52 ? (
              <>
                <div style={{height: 14}} />
                <Cmd cmd="ai-lockfile verify" frame={frame} start={T4 + 52} blink={blink} />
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
