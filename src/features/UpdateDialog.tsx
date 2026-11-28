import { getBackend } from '../lib/backend';
import { formatBytes } from '../lib/format';
import { useUi } from '../store/ui';
import { errorText, useUpdate } from '../store/update';
import { Button, Caption, Dialog } from '../components/ui';
import { FILE_MANAGER, THIS_MACHINE } from '../lib/platform';

function formatDate(iso: string | null): string | null {
  if (!iso) return null;
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  // A bare date is a calendar day, not a moment: shown in local time it would be the day
  // before for anyone west of Greenwich.
  const dayOnly = /^\d{4}-\d{2}-\d{2}$/.test(iso.trim());
  return date.toLocaleDateString(undefined, { year: 'numeric', month: 'long', day: 'numeric', ...(dayOnly && { timeZone: 'UTC' }) });
}

/** Release zips are named after Node's architecture names; say it the way Apple does. */
function archLabel(arch: string): string {
  return arch === 'arm64' ? 'Apple silicon' : arch === 'x64' ? 'Intel' : arch;
}

/** "/Users/me/Downloads/x.zip" reads better as "~/Downloads/x.zip". */
function homeRelative(path: string): string {
  return path.replace(/^\/Users\/[^/]+\//, '~/');
}

/** What the latest check found, with the download of the new version. */
export function UpdateDialog({ onClose }: { onClose: () => void }) {
  const check = useUpdate((s) => s.check);
  const currentVersion = useUpdate((s) => s.currentVersion);
  const download = useUpdate((s) => s.download);
  const startDownload = useUpdate((s) => s.startDownload);
  const showToast = useUi((s) => s.showToast);

  if (!check?.updateAvailable) {
    return (
      <Dialog title="Software update" onClose={onClose} width={420} footer={<Button className="ml-auto" onClick={onClose}>Close</Button>}>
        <div className="p-5 text-[13px] text-muted">
          Proxyboy <span className="selectable font-mono text-[12px] text-fg">{check?.currentVersion ?? currentVersion}</span> is the latest version.
        </div>
      </Dialog>
    );
  }

  const published = formatDate(check.publishedAt);
  const file = check.download;
  const reveal = async (path: string) => {
    try {
      await (await getBackend()).revealDownloadedUpdate(path);
    } catch (error) {
      showToast(errorText(error));
    }
  };

  return (
    <Dialog
      title="Software update"
      onClose={onClose}
      width={540}
      footer={
        <>
          <div className="min-w-0 flex-1 text-[11px] text-faint">{file && (download.status === 'idle' || download.status === 'downloading') && 'The zip is saved to your Downloads folder.'}</div>
          <Button onClick={onClose}>Close</Button>
          {file && download.status === 'idle' && (
            <Button onClick={startDownload}>Download</Button>
          )}
          {download.status === 'downloading' && (
            <Button disabled>Downloading…</Button>
          )}
          {download.status === 'failed' && (
            <Button onClick={startDownload}>Try again</Button>
          )}
          {download.status === 'done' && (
            <Button variant="signal" onClick={() => reveal(download.path)}>
              Show in {FILE_MANAGER}
            </Button>
          )}
        </>
      }
    >
      <div className="flex flex-col gap-4 p-5">
        <div>
          <div className="text-[13px] font-semibold">Proxyboy {check.latestVersion} is available</div>
          <div className="mt-1 text-[13px] text-muted">
            You have <span className="selectable font-mono text-[12px]">{check.currentVersion}</span> → <span className="selectable font-mono text-[12px] text-fg">{check.latestVersion}</span>
            {published && <> · published {published}</>}
          </div>
        </div>

        <div>
          <Caption className="mb-1.5">What's new</Caption>
          <div className="selectable flex max-h-[240px] flex-col gap-3 overflow-auto border-t border-line pt-2.5 text-[13px] leading-[1.5] break-words">
            {check.changelog.length === 0 && <span className="text-[11px] text-faint">No change log.</span>}
            {check.changelog.map((entry) => {
              const released = formatDate(entry.date);
              return (
                <section key={entry.version}>
                  <div className="flex items-baseline gap-2">
                    <span className="font-mono text-[12px] text-fg">{entry.version}</span>
                    {released && <span className="text-[11px] text-faint">{released}</span>}
                  </div>
                  {entry.changes.length > 0 && (
                    <ul className="mt-1 list-disc pl-5 marker:text-faint">
                      {entry.changes.map((change, index) => (
                        <li key={index}>{change}</li>
                      ))}
                    </ul>
                  )}
                </section>
              );
            })}
          </div>
        </div>

        {file ? (
          <div className="flex flex-col gap-2">
            <div className="flex items-baseline gap-2">
              <span className="selectable min-w-0 truncate font-mono text-[12px]">{file.fileName}</span>
              {file.size !== null && <span className="shrink-0 font-mono text-[12px] text-muted">{formatBytes(file.size)}</span>}
            </div>
            {download.status === 'done' && (
              <div className="rounded-[5px] border border-line p-3 text-[13px]" role="status">
                <div className="min-w-0">
                  <span className="text-signal-fg">Saved to</span> <span className="selectable font-mono text-[12px] break-all">{homeRelative(download.path)}</span>
                </div>
                <div className="mt-2 text-muted">To install, quit Proxyboy, unzip the file and replace Proxyboy.app in Applications with the new one.</div>
              </div>
            )}
            {download.status === 'failed' && (
              <div className="selectable rounded-[5px] border border-line p-3 text-[13px] break-words text-err" role="alert">
                {download.error}
              </div>
            )}
          </div>
        ) : (
          <div className="rounded-[5px] border border-line p-3 text-[13px] text-muted">This release has no download for {THIS_MACHINE} ({archLabel(check.arch)}), so there is nothing to download here.</div>
        )}
      </div>
    </Dialog>
  );
}
