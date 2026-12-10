import {Composition} from 'remotion';
import {Demo} from './Demo';

export const Root = () => (
  <Composition
    id="Demo"
    component={Demo}
    durationInFrames={450}
    fps={30}
    width={1280}
    height={720}
  />
);
