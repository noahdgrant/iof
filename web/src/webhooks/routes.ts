import { createRoute } from "@tanstack/react-router";

import { shell } from "../shell/route.tsx";
import { WebhookPage } from "./WebhookPage.tsx";
import { WebhooksPage } from "./WebhooksPage.tsx";

export const webhooks = createRoute({ getParentRoute: () => shell, path: "webhooks", component: WebhooksPage });
export const webhook = createRoute({ getParentRoute: () => shell, path: "webhooks/$id", component: WebhookPage });
