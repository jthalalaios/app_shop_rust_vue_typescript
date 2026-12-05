//! database/seeders: demo accounts, categories, a product catalog and bulk users.
//! Every seeder is idempotent: running it twice changes nothing.

use anyhow::{Context, Result, bail};
use chrono::{Duration, Utc};
use sqlx::PgPool;

use crate::{policies::Role, services::passwords::Passwords, support::slug::slugify};

/// Small deterministic PRNG (xorshift64*): same catalog on every machine, no extra crates
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len() as u64) as usize]
    }
}

const CATALOG: &[(&str, &[&str])] = &[
    (
        "Electronics",
        &["Headphones", "Smartwatch", "Bluetooth Speaker", "Keyboard", "Wireless Mouse", "4K Monitor", "Power Bank", "Webcam"],
    ),
    ("Books", &["Novel", "Cookbook", "Travel Guide", "Poetry Anthology", "World Atlas", "Notebook Journal"]),
    (
        "Home & Kitchen",
        &["Electric Kettle", "Blender", "Cookware Set", "Desk Lamp", "Throw Cushion", "Knife Set", "Coffee Grinder"],
    ),
    ("Fashion", &["Denim Jacket", "Sneakers", "Leather Backpack", "Wool Scarf", "Sunglasses", "Wristwatch"]),
    (
        "Sports & Outdoors",
        &["Yoga Mat", "Dumbbell Pair", "Running Shoes", "Water Bottle", "Tennis Racket", "Bike Helmet", "Camping Tent"],
    ),
    ("Toys & Games", &["Jigsaw Puzzle", "Building Blocks", "Plush Bear", "Board Game", "RC Car", "Stunt Kite"]),
    ("Beauty", &["Face Serum", "Lipstick", "Eau de Parfum", "Hair Dryer", "Moisturizer", "Nail Care Kit"]),
    ("Garden", &["Ceramic Planter", "Garden Hose", "Pruning Shears", "Bird Feeder", "Herb Seed Kit", "Solar Lantern"]),
];

const ADJECTIVES: &[&str] = &[
    "Premium",
    "Classic",
    "Smart",
    "Eco",
    "Compact",
    "Deluxe",
    "Ultra",
    "Vintage",
    "Modern",
    "Pro",
    "Essential",
    "Urban",
    "Nordic",
    "Aero",
];

const BLURBS: &[&str] = &[
    "Built to last with carefully selected materials and a clean, timeless design.",
    "A customer favourite: thoughtful details, reliable everyday performance.",
    "Lightweight, durable and designed for the way you actually live.",
    "Our best-selling model, refined with feedback from thousands of buyers.",
    "Great value without compromise. Backed by a two-year warranty.",
    "Sustainably made and shipped in plastic-free packaging.",
];

fn demo_password() -> Result<String> {
    let password = std::env::var("SEED_DEMO_PASSWORD").unwrap_or_default();
    if password.len() < 10 {
        bail!("set SEED_DEMO_PASSWORD (at least 10 characters) to seed demo accounts");
    }
    Ok(password)
}

pub async fn run(db: &PgPool, product_count: usize) -> Result<()> {
    seed_accounts(db).await?;
    seed_categories(db).await?;
    seed_products(db, product_count).await?;
    Ok(())
}

async fn seed_accounts(db: &PgPool) -> Result<()> {
    let hash = Passwords::hash_blocking(&demo_password()?)?;
    let accounts = [
        ("Ada Admin", "admin@shop.test", Role::Admin),
        ("Oscar Operator", "operator@shop.test", Role::Operator),
        ("Uma User", "user@shop.test", Role::User),
    ];
    for (name, email, role) in accounts {
        sqlx::query(
            "INSERT INTO users (name, email, password_hash, role, email_verified_at) VALUES ($1, $2, $3, $4, now())
             ON CONFLICT (email) DO NOTHING",
        )
        .bind(name)
        .bind(email)
        .bind(&hash)
        .bind(role.as_str())
        .execute(db)
        .await?;
    }
    tracing::info!("demo accounts: admin@shop.test, operator@shop.test, user@shop.test");
    Ok(())
}

async fn seed_categories(db: &PgPool) -> Result<()> {
    for (name, _) in CATALOG {
        sqlx::query("INSERT INTO categories (name, slug) VALUES ($1, $2) ON CONFLICT (slug) DO NOTHING")
            .bind(name)
            .bind(slugify(name))
            .execute(db)
            .await?;
    }
    Ok(())
}

async fn seed_products(db: &PgPool, count: usize) -> Result<()> {
    let existing: i64 = sqlx::query_scalar("SELECT count(*) FROM products").fetch_one(db).await?;
    if existing > 0 {
        tracing::info!(existing, "products already seeded");
        return Ok(());
    }

    let mut category_ids = Vec::new();
    for (name, nouns) in CATALOG {
        let id: i64 = sqlx::query_scalar("SELECT id FROM categories WHERE slug = $1")
            .bind(slugify(name))
            .fetch_one(db)
            .await
            .with_context(|| format!("category {name} missing"))?;
        category_ids.push((id, *nouns));
    }

    let mut rng = Rng(0x5EED_CAFE_F00D_BEEF);
    let now = Utc::now();
    for chunk_start in (0..count).step_by(1000) {
        let n = (count - chunk_start).min(1000);
        let (mut cats, mut names, mut slugs, mut descs) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        let (mut prices, mut stocks, mut created) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..n {
            let (cat_id, nouns) = category_ids[rng.below(category_ids.len() as u64) as usize];
            let model = format!("{}{}", (b'A' + rng.below(26) as u8) as char, 100 + chunk_start + i);
            let name = format!("{} {} {model}", rng.pick(ADJECTIVES), rng.pick(nouns));
            slugs.push(slugify(&name));
            descs.push(format!("{} {}", rng.pick(BLURBS), rng.pick(BLURBS)));
            names.push(name);
            cats.push(cat_id);
            // 4.99 .. 999.99, ending in .99
            prices.push((rng.below(1000) as i64 * 100 + 499).min(99_999));
            // ~6% sold out
            stocks.push(if rng.below(100) < 6 { 0 } else { rng.below(250) as i32 + 1 });
            created.push(now - Duration::minutes(rng.below(60 * 24 * 180) as i64));
        }
        sqlx::query(
            "INSERT INTO products (category_id, name, slug, description, price_cents, stock, created_at, updated_at)
             SELECT c, n, s, d, p, st, t, t
             FROM UNNEST($1::bigint[], $2::text[], $3::text[], $4::text[], $5::bigint[], $6::int[], $7::timestamptz[])
                  AS x(c, n, s, d, p, st, t)",
        )
        .bind(&cats)
        .bind(&names)
        .bind(&slugs)
        .bind(&descs)
        .bind(&prices)
        .bind(&stocks)
        .bind(&created)
        .execute(db)
        .await?;
    }
    tracing::info!(count, "products seeded");
    Ok(())
}

/// `users:bulk-seed N`: member1@shop.test .. memberN@shop.test, all with the demo password.
/// One Argon2 hash is shared (hashing 100k passwords would take minutes and prove nothing).
pub async fn bulk_users(db: &PgPool, count: i64) -> Result<u64> {
    let hash = Passwords::hash_blocking(&demo_password()?)?;
    let mut inserted = 0;
    let batch = 10_000;
    let mut start = 1;
    while start <= count {
        let end = (start + batch - 1).min(count);
        inserted += sqlx::query(
            "INSERT INTO users (name, email, password_hash, role, created_at, updated_at, email_verified_at)
             SELECT 'Member ' || g, 'member' || g || '@shop.test', $3, 'user',
                    now() - (g % 365) * interval '1 day', now(), now()
             FROM generate_series($1::bigint, $2::bigint) AS g
             ON CONFLICT (email) DO NOTHING",
        )
        .bind(start)
        .bind(end)
        .bind(&hash)
        .execute(db)
        .await?
        .rows_affected();
        start = end + 1;
    }
    Ok(inserted)
}

/// `users:create-admin`: bootstrap the first admin in production (password from ADMIN_PASSWORD)
pub async fn create_admin(db: &PgPool, email: &str, name: &str) -> Result<()> {
    let email = email.trim().to_lowercase();
    if !email.contains('@') || email.len() > 254 {
        bail!("invalid email");
    }
    let password = std::env::var("ADMIN_PASSWORD").unwrap_or_default();
    if password.len() < 12 {
        bail!("set ADMIN_PASSWORD (at least 12 characters); it is read from the environment so it never shows in `ps`");
    }
    let hash = Passwords::hash_blocking(&password)?;
    let created = sqlx::query(
        "INSERT INTO users (name, email, password_hash, role, email_verified_at) VALUES ($1, $2, $3, 'admin', now())
         ON CONFLICT (email) DO NOTHING",
    )
    .bind(name.trim())
    .bind(&email)
    .bind(hash)
    .execute(db)
    .await?
    .rows_affected();
    if created == 0 {
        bail!("{email} already exists");
    }
    Ok(())
}
