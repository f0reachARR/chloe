import { Anchor, Center, Stack, Text, Title } from '@mantine/core';
import { Link } from '@tanstack/react-router';

// A path the web UI does not have. Opened from the address bar, the gateway answers such a path
// with a 404 before the web UI loads; this is for links inside the web UI (and the Vite dev server).
export function NotFoundPage() {
  return (
    <Center mih="100dvh" p="md">
      <Stack align="center" gap="xs">
        <Title order={2}>Page not found</Title>
        <Text c="dimmed">There is no page at {window.location.pathname}.</Text>
        <Anchor component={Link} to="/inbox">
          Go to Inbox
        </Anchor>
      </Stack>
    </Center>
  );
}
