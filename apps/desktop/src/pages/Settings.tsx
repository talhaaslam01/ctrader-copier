import {
  Badge,
  Button,
  Card,
  Code,
  Group,
  Loader,
  Modal,
  PasswordInput,
  SegmentedControl,
  Stack,
  Switch,
  Text,
  TextInput,
  Title,
  useMantineColorScheme,
} from '@mantine/core';
import { useForm } from '@mantine/form';
import { notifications } from '@mantine/notifications';
import { IconCheck, IconKey, IconLogin, IconLogout } from '@tabler/icons-react';
import { useInterval } from '@mantine/hooks';
import { useEffect, useState } from 'react';
import { errorMessage } from '../api/backend';
import type { CredentialsInfo, SecretStorage, TokenStatus } from '../api/types';
import { tokenExpiry } from '../lib/format';
import { type AlertPrefs, chime, loadAlertPrefs, saveAlertPrefs } from '../lib/alerts';
import { useUpdate } from '../state/update';
import { InfoNote } from '../components/InfoNote';
import { PageHeader } from '../components/PageHeader';
import { CardSkeleton } from '../components/Skeletons';
import { useCopier } from '../state/CopierContext';

function CredentialsCard({ info, onSaved }: { info: CredentialsInfo; onSaved(): void }) {
  const { backend } = useCopier();
  const fromEnv = info.source === 'env';
  const form = useForm({
    initialValues: { clientId: info.clientId, clientSecret: '', redirectUri: info.redirectUri || 'http://localhost:8765/callback' },
    validate: {
      clientId: (v) => (v.trim() ? null : 'Required'),
      clientSecret: (v) => (v.trim() || info.hasSecret ? null : 'Required'),
      redirectUri: (v) => {
        try {
          new URL(v.trim());
          return null;
        } catch {
          return 'Enter a full URL, e.g. http://localhost:8765/callback';
        }
      },
    },
  });

  const save = form.onSubmit(async (v) => {
    try {
      await backend.saveCredentials({ clientId: v.clientId, clientSecret: v.clientSecret.trim() || null, redirectUri: v.redirectUri });
      form.setFieldValue('clientSecret', '');
      form.resetDirty();
      notifications.show({ color: 'green', title: 'Credentials saved', message: 'Now sign in with your cTrader ID.' });
      onSaved();
    } catch (e) {
      notifications.show({ color: 'red', title: 'Could not save', message: errorMessage(e) });
    }
  });

  return (
    <Card>
      <Group justify="space-between" mb={4}>
        <Title order={4}>Open API application</Title>
        {info.source !== 'none' && <Badge color="green" leftSection={<IconCheck size={12} />}>Configured</Badge>}
      </Group>
      <Text size="sm" c="dimmed" mb="md">
        From your app at openapi.ctrader.com. The redirect URI must match one registered there exactly.
      </Text>
      {fromEnv && (
        <InfoNote mb="md">
          These come from environment variables / <Code>.env</Code>, which take priority. Edit them there.
        </InfoNote>
      )}
      <form onSubmit={save}>
        <Stack gap="sm" maw={560}>
          <TextInput label="Client ID" disabled={fromEnv} {...form.getInputProps('clientId')} />
          <PasswordInput
            label="Client secret"
            disabled={fromEnv}
            placeholder={info.hasSecret ? 'Saved — leave empty to keep it' : ''}
            {...form.getInputProps('clientSecret')}
          />
          <TextInput
            label="Redirect URI"
            description="A local address (like http://localhost:8765/callback) lets sign-in finish automatically."
            disabled={fromEnv}
            {...form.getInputProps('redirectUri')}
          />
          {!fromEnv && (
            <Group>
              <Button type="submit" leftSection={<IconKey size={16} />} disabled={!form.isDirty()}>
                Save credentials
              </Button>
            </Group>
          )}
        </Stack>
      </form>
    </Card>
  );
}

function TokenExpiryInfo({ token }: { token: TokenStatus }) {
  const [now, setNow] = useState(Date.now());
  const ticker = useInterval(() => setNow(Date.now()), 60_000);
  useEffect(() => {
    ticker.start();
    return ticker.stop;
  }, [ticker]);
  const t = tokenExpiry(token.expiresAtMs, token.renewWithinDays, now);
  const days = token.renewWithinDays;
  const look = {
    ok: {
      badge: <Badge color="green">Valid</Badge>,
      note: `Renewed automatically once fewer than ${days} days remain, whenever the app connects to cTrader, so you stay signed in.`,
    },
    renewSoon: {
      badge: <Badge color="amber">Renews soon</Badge>,
      note: 'It will be renewed the next time the app connects to cTrader, e.g. when it loads your accounts or starts the copier.',
    },
    expired: {
      badge: <Badge color="red">Expired</Badge>,
      note: 'The app will try to renew it the next time it connects to cTrader. If that fails, sign in again.',
    },
  }[t.state];
  return (
    <div className="token-info" data-testid="token-expiry">
      <Group justify="space-between" align="flex-start" wrap="nowrap">
        <Stack gap={2}>
          <Text size="sm" fw={500}>
            Access token
          </Text>
          <Text size="sm">
            {t.state === 'expired' ? 'Expired' : 'Expires'} {t.date}{' '}
            <Text span c="dimmed" size="sm">
              ({t.relative})
            </Text>
          </Text>
          <Text size="xs" c="dimmed">
            {look.note}
          </Text>
        </Stack>
        {look.badge}
      </Group>
    </div>
  );
}

function SignInCard({ signedIn, token, canSignIn, onChanged }: { signedIn: boolean; token: TokenStatus | null; canSignIn: boolean; onChanged(): void }) {
  const { backend, summary, refreshAccounts } = useCopier();
  const [waiting, setWaiting] = useState(false);
  const [pasted, setPasted] = useState('');
  const [pasteError, setPasteError] = useState<string | null>(null);

  const signIn = async () => {
    setWaiting(true);
    setPasted('');
    setPasteError(null);
    try {
      const n = await backend.signIn();
      notifications.show({ color: 'green', title: 'Signed in', message: `Access granted to ${n} account${n === 1 ? '' : 's'}.` });
      onChanged();
      void refreshAccounts();
    } catch (e) {
      const msg = errorMessage(e);
      if (!msg.includes('cancelled')) notifications.show({ color: 'red', title: 'Sign-in failed', message: msg });
    } finally {
      setWaiting(false);
    }
  };

  const submitPasted = async () => {
    try {
      await backend.submitSignInUrl(pasted.trim());
    } catch (e) {
      setPasteError(errorMessage(e));
    }
  };

  const signOut = async () => {
    try {
      await backend.signOut();
      onChanged();
    } catch (e) {
      notifications.show({ color: 'red', title: 'Could not sign out', message: errorMessage(e) });
    }
  };

  return (
    <Card>
      <Group justify="space-between" mb={4}>
        <Title order={4}>cTrader account</Title>
        {signedIn ? <Badge color="green" leftSection={<IconCheck size={12} />}>Signed in</Badge> : <Badge color="gray">Not signed in</Badge>}
      </Group>
      <Text size="sm" c="dimmed" mb="md">
        Sign in with your cTrader ID and grant access to every FTMO account you want to copy between. If you add a new account later, sign in again to
        grant access to it.
      </Text>
      {signedIn && token && <TokenExpiryInfo token={token} />}
      <Group>
        <Button leftSection={<IconLogin size={16} />} onClick={signIn} disabled={!canSignIn}>
          {signedIn ? 'Sign in again' : 'Sign in with cTrader'}
        </Button>
        {signedIn && (
          <Button variant="default" leftSection={<IconLogout size={16} />} onClick={signOut} disabled={summary.running + summary.busy > 0}>
            Sign out
          </Button>
        )}
      </Group>
      {!canSignIn && (
        <Text size="sm" c="dimmed" mt="xs">
          Save the Open API credentials first.
        </Text>
      )}

      <Modal opened={waiting} onClose={() => void backend.cancelSignIn()} title={<Text fw={600}>Sign in with cTrader</Text>} centered size="lg" radius="lg">
        <Stack>
          <Group gap="sm">
            <Loader size="sm" />
            <Text>Finish signing in in your browser…</Text>
          </Group>
          <Text size="sm" c="dimmed">
            If the browser shows an error page after you allow access, copy the full address from its address bar and paste it here.
          </Text>
          <TextInput
            placeholder="https://…?code=…"
            value={pasted}
            onChange={(e) => {
              setPasted(e.currentTarget.value);
              setPasteError(null);
            }}
            error={pasteError}
          />
          <Group justify="flex-end">
            <Button variant="default" onClick={() => void backend.cancelSignIn()}>
              Cancel
            </Button>
            <Button onClick={submitPasted} disabled={!pasted.trim()}>
              Continue
            </Button>
          </Group>
        </Stack>
      </Modal>
    </Card>
  );
}

function AlertsCard() {
  const { backend } = useCopier();
  const [prefs, setPrefs] = useState<AlertPrefs>(loadAlertPrefs);
  const [autostart, setAutostart] = useState<boolean | null>(null);
  const [tray, setTray] = useState(true);
  useEffect(() => {
    backend.autostartEnabled().then(setAutostart, () => setAutostart(null));
    backend.trayAvailable().then(setTray, () => setTray(true));
  }, [backend]);

  const update = (patch: Partial<AlertPrefs>) => {
    const next = { ...prefs, ...patch };
    setPrefs(next);
    saveAlertPrefs(next);
    if (patch.closeToTray !== undefined) void backend.setCloseToTray(next.closeToTray);
  };
  const toggleAutostart = async (on: boolean) => {
    try {
      await backend.setAutostart(on);
      setAutostart(on);
    } catch (e) {
      notifications.show({ color: 'red', title: 'Could not change start-up setting', message: errorMessage(e) });
    }
  };

  return (
    <Card>
      <Title order={4} mb={4}>
        Alerts & background
      </Title>
      <Text size="sm" c="dimmed" mb="md">
        Alerts fire for failed copies, warnings (loss guards, panic) and connection problems.
      </Text>
      <Stack gap="md">
        <Switch label="Desktop notifications" checked={prefs.notifications} onChange={(e) => update({ notifications: e.currentTarget.checked })} />
        <Group gap="sm">
          <Switch label="Sound" checked={prefs.sound} onChange={(e) => update({ sound: e.currentTarget.checked })} />
          <Button variant="subtle" size="xs" onClick={chime}>
            Test sound
          </Button>
        </Group>
        <Switch
          label="Keep running in the tray when the window is closed"
          description={
            tray
              ? "The copier keeps working; quit from the tray icon's menu."
              : 'No system tray on this desktop (e.g. WSL), so closing the window quits the app.'
          }
          checked={tray && prefs.closeToTray}
          disabled={!tray}
          onChange={(e) => update({ closeToTray: e.currentTarget.checked })}
          data-testid="tray-switch"
        />
        <Switch
          label="Start with Windows"
          description={autostart === null ? 'Only available in the desktop app.' : 'Opens the app when you sign in to Windows.'}
          checked={autostart ?? false}
          disabled={autostart === null}
          onChange={(e) => void toggleAutostart(e.currentTarget.checked)}
          data-testid="autostart-switch"
        />
      </Stack>
    </Card>
  );
}

function AppearanceCard() {
  const { colorScheme, setColorScheme } = useMantineColorScheme();
  return (
    <Card>
      <Title order={4} mb="md">
        Appearance
      </Title>
      <SegmentedControl
        maw={480}
        value={colorScheme}
        onChange={(v) => setColorScheme(v as 'dark' | 'light' | 'auto')}
        data={[
          { value: 'dark', label: 'Dark' },
          { value: 'light', label: 'Light' },
          { value: 'auto', label: 'Follow system' },
        ]}
        aria-label="Theme"
      />
    </Card>
  );
}

function AboutCard({ dataDir, secretStorage }: { dataDir: string; secretStorage: SecretStorage }) {
  const { summary } = useCopier();
  const { current, result, checking, installing, error, auto, setAuto, check, install, restart, download } = useUpdate();
  const latest = result?.updateAvailable ? result.latest : null;
  const active = summary.running + summary.busy > 0;
  return (
    <Card>
      <Group justify="space-between" mb="md">
        <Title order={4}>About & updates</Title>
        <Text size="sm" c="dimmed" className="tabular">
          Version {current ?? '…'}
        </Text>
      </Group>
      <Switch
        label="Install updates automatically"
        description="Checks once a day and installs new versions in the background. They are used from the next start; the app never restarts on its own."
        checked={auto}
        onChange={(e) => setAuto(e.currentTarget.checked)}
        mb="md"
      />
      <Group mb="sm">
        <Button variant="default" onClick={() => void check()} loading={checking} disabled={installing}>
          Check for updates
        </Button>
        {latest &&
          (result!.ready ? (
            <Button onClick={() => void restart()} disabled={active}>
              Restart to update
            </Button>
          ) : result!.installable ? (
            <Button onClick={() => void install()} loading={installing}>
              Install v{latest.version}
            </Button>
          ) : (
            <Button onClick={download}>Download v{latest.version}</Button>
          ))}
      </Group>
      {latest && result!.ready && (
        <Text size="sm" mb="sm" data-testid="update-ready">
          v{latest.version} is installed.{' '}
          {active ? 'Stop the copier to restart now, or it is used the next time you open the app.' : 'Restart to use it now, or it is used the next time you open the app.'}
        </Text>
      )}
      {error && (
        <Group gap="xs" mb="sm">
          <Text size="sm" c="red">
            {error}
          </Text>
          {latest && !result!.ready && (
            <Button variant="subtle" size="xs" onClick={download}>
              Open the download page
            </Button>
          )}
        </Group>
      )}
      {result && !result.updateAvailable && (
        <Text size="sm" c="green" mb="sm" data-testid="up-to-date">
          You're on the latest version.
        </Text>
      )}
      {latest && (
        <div className="token-info" data-testid="update-notes">
          <Text size="sm" fw={500} mb={4}>
            What's new in v{latest.version}
          </Text>
          <Text size="sm" c="dimmed" style={{ whiteSpace: 'pre-wrap' }}>
            {latest.notes || 'See the release page for details.'}
          </Text>
        </div>
      )}
      <Text size="sm" fw={500} mt="sm">
        Data folder
      </Text>
      <Text size="xs" c="dimmed">
        {secretStorage === 'keychain'
          ? 'Your sign-in and client secret are in the Windows Credential Manager. Settings (copier.toml), activity log and trade history are stored in:'
          : 'Sign-in, settings (copier.toml), activity log and trade history are stored in:'}
      </Text>
      <Code block mt="xs">
        {dataDir}
      </Code>
    </Card>
  );
}

export function Settings() {
  const { overview, refreshOverview } = useCopier();
  if (!overview) {
    return (
      <>
        <PageHeader title="Settings" description="Connection to cTrader and app preferences." />
        <Stack gap="lg">
          <CardSkeleton lines={4} />
          <CardSkeleton lines={3} />
        </Stack>
      </>
    );
  }
  return (
    <>
      <PageHeader title="Settings" description="Connection to cTrader and app preferences." />
      <Stack gap="lg">
        <CredentialsCard key={`${overview.credentials.source}-${overview.credentials.clientId}`} info={overview.credentials} onSaved={refreshOverview} />
        <SignInCard signedIn={overview.signedIn} token={overview.token} canSignIn={overview.credentials.source !== 'none'} onChanged={refreshOverview} />
        <AlertsCard />
        <AppearanceCard />
        <AboutCard dataDir={overview.dataDir} secretStorage={overview.secretStorage} />
      </Stack>
    </>
  );
}
