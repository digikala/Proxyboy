import { Caption, Card } from '../../components/ui';

const API: { object: string; fields: string }[] = [
  { object: 'request', fields: 'method · scheme · host · port · path · headers · queries · body' },
  { object: 'response', fields: 'statusCode · headers · body · bodyFilePath' },
  { object: 'context.sharedState', fields: 'kept between calls, shared by all scripts, gone when you quit' },
];

const LIMITS = [
  'No network, timers, imports or files.',
  'A call is stopped after 5 seconds.',
  'Bodies over 20 MB skip the script.',
  'A script that fails leaves the flow unchanged.',
  'Mocked responses are not passed through onResponse.',
];

/** The right rail of Scripting: what a script gets to change, and what it cannot do. */
export function ScriptReference() {
  return (
    <div className="flex flex-col gap-3.5">
      <div className="flex flex-col gap-2">
        <Caption>What a script can change</Caption>
        {API.map((item) => (
          <Card key={item.object} className="flex flex-col gap-1 px-3 py-2.5 font-mono text-[12px]">
            <span className="font-semibold">{item.object}</span>
            <span className="leading-[1.6] text-muted">{item.fields}</span>
          </Card>
        ))}
      </div>
      <div className="flex flex-col gap-2">
        <Caption>Limits</Caption>
        <ul className="flex list-disc flex-col gap-1.5 pl-4 text-[12px] text-muted">
          {LIMITS.map((limit) => (
            <li key={limit}>{limit}</li>
          ))}
        </ul>
      </div>
    </div>
  );
}
