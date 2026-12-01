#!/bin/sh
# Set up a Stripe account for HasteClip's plans: the products, their prices
# (found by lookup key: plus_month, plus_year, pro_month, pro_year) and the
# customer portal (switch plan, update card, cancel). Safe to run again: what
# exists is left as it is.
#
# Uses the Stripe CLI as it's signed in (`stripe login`, then pick the
# sandbox). For the live account: `stripe switch <account> --live`, then run
# this with STRIPE_LIVE=1 (the CLI wants --live after the command), and
# `stripe switch` back to the sandbox after.
#
# The prices are what `src/billing.rs` says each plan costs; change both
# together. They include VAT and sales tax: what's shown is what's paid.
# (Checkout also offers the buyer's own currency, with Stripe's conversion
# fee: Managed Payments doesn't let that be turned off.) Tax: Managed Payments needs an eligible tax code on each product
# (TAX_CODE, SaaS for personal use by default).
set -eu
STRIPE=${STRIPE:-stripe}
TAX_CODE=${TAX_CODE:-txcd_10103000}

# A Stripe CLI call, in live mode with STRIPE_LIVE set.
s() {
    $STRIPE "$@" ${STRIPE_LIVE:+--live}
}

# The id of an active price with this lookup key, if there is one.
price_id() {
    s get /v1/prices -d "lookup_keys[]=$1" -d active=true | sed -n 's/^ *"id": "\(price_[^"]*\)".*/\1/p' | head -1
}

# The product a plan's prices hang off: the one its monthly price is for,
# else a new one. (Not found by searching: Stripe's search lags behind new
# products by up to a minute.)
product() { # key name storage
    existing=$(s get /v1/prices -d "lookup_keys[]=$1_month" -d active=true |
        sed -n 's/^ *"product": "\(prod_[^"]*\)".*/\1/p' | head -1)
    if [ -n "$existing" ]; then
        echo "$existing"
        return
    fi
    s post /v1/products -d "name=HasteClip $2" -d "description=$3 of cloud storage, and share links that never stop working" \
        -d "tax_code=$TAX_CODE" -d "metadata[plan]=$1" | sed -n 's/^ *"id": "\(prod_[^"]*\)".*/\1/p' | head -1
}

price() { # product key interval cents
    if [ -n "$(price_id "$2_$3")" ]; then
        echo "  $2_$3: already there"
        return
    fi
    s post /v1/prices -d "product=$1" -d "currency=usd" -d "unit_amount=$4" -d "recurring[interval]=$3" \
        -d "lookup_key=$2_$3" -d "nickname=$2 $3ly" -d "tax_behavior=inclusive" >/dev/null
    echo "  $2_$3: made"
}

plus=$(product plus Plus "500 GB")
pro=$(product pro Pro "1 TB")
echo "products: plus $plus, pro $pro"
price "$plus" plus month 500
price "$plus" plus year 5000
price "$pro" pro month 900
price "$pro" pro year 9000

# The portal: switching between the four prices, new cards, and cancelling
# at the end of the period; one of each plan, never more. Moving up (Plus to
# Pro, monthly to yearly) happens at once, the difference for the rest of the
# period charged then (always_invoice: on the next bill, it would look like
# a surprise). Moving down (Pro to Plus, yearly to monthly) happens when
# what's paid for runs out, so nobody pays for time they don't get (the API's
# billing::waits says the same). The account's default portal settings are
# updated (made, if it has none). Stripe only shows which products can be
# switched between when asked: expand[]=features.subscription_update.products.
config=$(s get /v1/billing_portal/configurations -d is_default=true -d limit=1 |
    sed -n 's/^ *"id": "\(bpc_[^"]*\)".*/\1/p' | head -1)
s post "/v1/billing_portal/configurations${config:+/$config}" \
    -d "business_profile[headline]=Your HasteClip plan" \
    -d "default_return_url=${APP_URL:-https://clips.hasteclip.com}/account" \
    -d "features[payment_method_update][enabled]=true" \
    -d "features[invoice_history][enabled]=true" \
    -d "features[subscription_cancel][enabled]=true" \
    -d "features[subscription_cancel][mode]=at_period_end" \
    -d "features[subscription_update][enabled]=true" \
    -d "features[subscription_update][default_allowed_updates][]=price" \
    -d "features[subscription_update][proration_behavior]=always_invoice" \
    -d "features[subscription_update][schedule_at_period_end][conditions][0][type]=decreasing_item_amount" \
    -d "features[subscription_update][schedule_at_period_end][conditions][1][type]=shortening_interval" \
    -d "features[subscription_update][products][0][product]=$plus" \
    -d "features[subscription_update][products][0][adjustable_quantity][enabled]=false" \
    -d "features[subscription_update][products][0][prices][]=$(price_id plus_month)" \
    -d "features[subscription_update][products][0][prices][]=$(price_id plus_year)" \
    -d "features[subscription_update][products][1][product]=$pro" \
    -d "features[subscription_update][products][1][adjustable_quantity][enabled]=false" \
    -d "features[subscription_update][products][1][prices][]=$(price_id pro_month)" \
    -d "features[subscription_update][products][1][prices][]=$(price_id pro_year)" >/dev/null
echo "portal: set up"
echo
echo "Next: forward webhooks to the local server, and put the secret it prints in .dev/env:"
echo "  stripe listen --forward-to localhost:8080/v1/billing/webhook \\"
echo "    --events checkout.session.completed,customer.subscription.created,customer.subscription.updated,customer.subscription.deleted"
