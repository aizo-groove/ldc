use crate::db::models::transaction::{
    CartLineInput, Payment, PaymentInput, Transaction, TransactionFull, TransactionLine,
};
use crate::nf525::chain::hash_transaction;
use crate::AppState;
use sqlx::SqlitePool;
use tauri::State;

#[tauri::command]
pub async fn create_transaction(
    state: State<'_, AppState>,
    session_id: String,
    transaction_type: String,
    lines: Vec<CartLineInput>,
    payments: Vec<PaymentInput>,
    discount_ttc: i64,
    ref_transaction_id: Option<String>,
) -> Result<TransactionFull, String> {
    record_transaction(
        state.db.as_ref(),
        &session_id,
        &transaction_type,
        &lines,
        &payments,
        discount_ttc,
        ref_transaction_id.as_deref(),
    )
    .await
}

/// Enregistre une transaction NF525 (lignes, paiements, stock, journal).
///
/// Tout se fait dans une seule transaction SQL : en cas d'erreur, rien n'est
/// écrit, ni maillon de chaîne orphelin ni stock décrémenté à moitié.
pub async fn record_transaction(
    pool: &SqlitePool,
    session_id: &str,
    transaction_type: &str,
    lines: &[CartLineInput],
    payments: &[PaymentInput],
    discount_ttc: i64,
    ref_transaction_id: Option<&str>,
) -> Result<TransactionFull, String> {
    let err = |e: sqlx::Error| e.to_string();

    // -- Calcul des totaux --
    let total_ht: i64 = lines
        .iter()
        .map(|l| l.unit_price_ht * l.quantity.abs() - l.discount_ttc)
        .sum::<i64>()
        - discount_ttc;

    let total_ttc: i64 = lines
        .iter()
        .map(|l| l.unit_price_ttc * l.quantity.abs() - l.discount_ttc)
        .sum::<i64>()
        - discount_ttc;

    let total_tva = total_ttc - total_ht;

    let mut tx = pool.begin().await.map_err(err)?;

    // -- Session ouverte --
    // Écriture sans effet : prend le verrou d'écriture SQLite dès le départ,
    // ce qui sérialise la séquence et empêche une clôture Z concurrente.
    let open = sqlx::query("UPDATE sessions SET status = status WHERE id = ? AND status = 'OPEN'")
        .bind(session_id)
        .execute(&mut *tx)
        .await
        .map_err(err)?;
    if open.rows_affected() != 1 {
        return Err("La caisse n'est pas ouverte : ouvrez une session avant d'encaisser.".into());
    }

    // -- Vérification des stocks, avant toute écriture fiscale --
    if transaction_type == "VENTE" {
        let mut demande: Vec<(&str, &str, i64)> = Vec::new();
        for line in lines {
            if let Some(pid) = line.product_id.as_deref() {
                match demande.iter_mut().find(|(id, _, _)| *id == pid) {
                    Some(entry) => entry.2 += line.quantity,
                    None => demande.push((pid, &line.product_name, line.quantity)),
                }
            }
        }
        for (pid, name, qty) in demande {
            let row: Option<(i64, Option<i64>)> =
                sqlx::query_as("SELECT track_stock, stock_qty FROM products WHERE id = ?")
                    .bind(pid)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(err)?;
            if let Some((1, stock)) = row {
                let available = stock.unwrap_or(0);
                if available < qty {
                    return Err(format!(
                        "Stock insuffisant pour « {} » : {} disponible(s), {} demandé(s).",
                        name, available, qty
                    ));
                }
            }
        }
    }

    // -- Séquence NF525 --
    let (sequence_no, previous_hash): (i64, Option<String>) = sqlx::query_as(
        "SELECT COALESCE(MAX(sequence_no), 0) + 1,
                (SELECT hash FROM transactions ORDER BY sequence_no DESC LIMIT 1)
         FROM transactions",
    )
    .fetch_one(&mut *tx)
    .await
    .map_err(err)?;

    let created_at = chrono::Utc::now()
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    let prev = previous_hash.as_deref().unwrap_or("GENESIS");
    let hash = hash_transaction(sequence_no, transaction_type, total_ttc, &created_at, prev);

    // -- Insertion transaction --
    let tx_id = uuid::Uuid::new_v4().to_string();
    sqlx::query(
        r#"INSERT INTO transactions
           (id, session_id, sequence_no, type, ref_transaction_id,
            total_ht, total_tva, total_ttc, discount_ttc,
            previous_hash, hash, created_at)
           VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
    )
    .bind(&tx_id)
    .bind(session_id)
    .bind(sequence_no)
    .bind(transaction_type)
    .bind(ref_transaction_id)
    .bind(total_ht)
    .bind(total_tva)
    .bind(total_ttc)
    .bind(discount_ttc)
    .bind(&previous_hash)
    .bind(&hash)
    .bind(&created_at)
    .execute(&mut *tx)
    .await
    .map_err(err)?;

    // -- Insertion des lignes --
    let mut inserted_lines = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let line_total_ht = line.unit_price_ht * line.quantity.abs() - line.discount_ttc;
        let line_total_ttc = line.unit_price_ttc * line.quantity.abs() - line.discount_ttc;
        let line_total_tva = line_total_ttc - line_total_ht;
        let line_id = uuid::Uuid::new_v4().to_string();
        let line_no = (i + 1) as i64;

        // product_id à null si le produit a été supprimé depuis l'ouverture de la commande.
        // product_name/sku sont figés : la traçabilité NF525 est conservée.
        let product_id: Option<String> = match &line.product_id {
            Some(pid) => {
                let exists: bool =
                    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM products WHERE id = ?)")
                        .bind(pid)
                        .fetch_one(&mut *tx)
                        .await
                        .map_err(err)?;
                exists.then(|| pid.clone())
            }
            None => None,
        };

        sqlx::query(
            r#"INSERT INTO transaction_lines
               (id, transaction_id, line_no, product_id, product_name, product_sku,
                quantity, unit_price_ttc, unit_price_ht, tva_rate_pct, discount_ttc,
                line_total_ht, line_total_tva, line_total_ttc)
               VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"#,
        )
        .bind(&line_id)
        .bind(&tx_id)
        .bind(line_no)
        .bind(&product_id)
        .bind(&line.product_name)
        .bind(&line.product_sku)
        .bind(line.quantity)
        .bind(line.unit_price_ttc)
        .bind(line.unit_price_ht)
        .bind(line.tva_rate_pct)
        .bind(line.discount_ttc)
        .bind(line_total_ht)
        .bind(line_total_tva)
        .bind(line_total_ttc)
        .execute(&mut *tx)
        .await
        .map_err(err)?;

        inserted_lines.push(TransactionLine {
            id: line_id,
            transaction_id: tx_id.clone(),
            line_no,
            product_id,
            product_name: line.product_name.clone(),
            product_sku: line.product_sku.clone(),
            quantity: line.quantity,
            unit_price_ttc: line.unit_price_ttc,
            unit_price_ht: line.unit_price_ht,
            tva_rate_pct: line.tva_rate_pct,
            discount_ttc: line.discount_ttc,
            line_total_ht,
            line_total_tva,
            line_total_ttc,
        });
    }

    // -- Mise à jour du stock (produits avec track_stock = 1) --
    for line in lines {
        if let Some(ref product_id) = line.product_id {
            let delta = if transaction_type == "AVOIR" {
                line.quantity
            } else {
                -line.quantity
            };
            sqlx::query(
                "UPDATE products SET stock_qty = stock_qty + ?, updated_at = ? WHERE id = ? AND track_stock = 1",
            )
            .bind(delta)
            .bind(&created_at)
            .bind(product_id)
            .execute(&mut *tx)
            .await
            .map_err(err)?;
        }
    }

    // -- Insertion des paiements --
    let mut inserted_payments = Vec::new();
    for pay in payments {
        let pay_id = uuid::Uuid::new_v4().to_string();
        let cash_change = pay.cash_given.map(|given| given - pay.amount);

        sqlx::query(
            r#"INSERT INTO payments
               (id, transaction_id, method, amount, cash_given, cash_change, reference)
               VALUES (?, ?, ?, ?, ?, ?, ?)"#,
        )
        .bind(&pay_id)
        .bind(&tx_id)
        .bind(&pay.method)
        .bind(pay.amount)
        .bind(pay.cash_given)
        .bind(cash_change)
        .bind(&pay.reference)
        .execute(&mut *tx)
        .await
        .map_err(err)?;

        inserted_payments.push(Payment {
            id: pay_id,
            transaction_id: tx_id.clone(),
            method: pay.method.clone(),
            amount: pay.amount,
            cash_given: pay.cash_given,
            cash_change,
            reference: pay.reference.clone(),
            created_at: created_at.clone(),
        });
    }

    // -- Journal --
    sqlx::query(
        r#"INSERT INTO journal_entries
           (sequence_no, event_type, entity_type, entity_id, payload)
           VALUES (
               (SELECT COALESCE(MAX(sequence_no), 0) + 1 FROM journal_entries),
               'TRANSACTION_CREATED', 'transaction', ?,
               json_object('sequence_no', ?, 'type', ?, 'total_ttc', ?)
           )"#,
    )
    .bind(&tx_id)
    .bind(sequence_no)
    .bind(transaction_type)
    .bind(total_ttc)
    .execute(&mut *tx)
    .await
    .map_err(err)?;

    let transaction = sqlx::query_as::<_, Transaction>("SELECT * FROM transactions WHERE id = ?")
        .bind(&tx_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(err)?;

    tx.commit().await.map_err(err)?;

    Ok(TransactionFull {
        transaction,
        lines: inserted_lines,
        payments: inserted_payments,
    })
}

#[tauri::command]
pub async fn get_transaction(
    state: State<'_, AppState>,
    transaction_id: String,
) -> Result<TransactionFull, String> {
    let pool = state.db.as_ref();

    let transaction = sqlx::query_as::<_, Transaction>("SELECT * FROM transactions WHERE id = ?")
        .bind(&transaction_id)
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;

    let lines = sqlx::query_as::<_, TransactionLine>(
        "SELECT * FROM transaction_lines WHERE transaction_id = ? ORDER BY line_no",
    )
    .bind(&transaction_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let payments = sqlx::query_as::<_, Payment>("SELECT * FROM payments WHERE transaction_id = ?")
        .bind(&transaction_id)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;

    Ok(TransactionFull {
        transaction,
        lines,
        payments,
    })
}

/// Retourne les N dernières transactions toutes sessions confondues (vue historique).
#[tauri::command]
pub async fn list_recent_transactions(
    state: State<'_, AppState>,
    limit: i64,
) -> Result<Vec<Transaction>, String> {
    let pool = state.db.as_ref();
    sqlx::query_as::<_, Transaction>("SELECT * FROM transactions ORDER BY sequence_no DESC LIMIT ?")
        .bind(limit)
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_transactions(
    state: State<'_, AppState>,
    session_id: String,
) -> Result<Vec<Transaction>, String> {
    let pool = state.db.as_ref();
    sqlx::query_as::<_, Transaction>(
        "SELECT * FROM transactions WHERE session_id = ? ORDER BY sequence_no",
    )
    .bind(&session_id)
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())
}

#[derive(sqlx::FromRow)]
struct ChainRow {
    sequence_no: i64,
    r#type: String,
    total_ttc: i64,
    created_at: String,
    previous_hash: Option<String>,
    hash: String,
}

/// Vérifie l'intégrité de toute la chaîne NF525.
#[tauri::command]
pub async fn verify_chain(state: State<'_, AppState>) -> Result<usize, String> {
    let pool = state.db.as_ref();

    let rows = sqlx::query_as::<_, ChainRow>(
        "SELECT sequence_no, type, total_ttc, created_at, previous_hash, hash
         FROM transactions ORDER BY sequence_no",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;

    let chain: Vec<(i64, String, i64, String, Option<String>, String)> = rows
        .into_iter()
        .map(|r| {
            (
                r.sequence_no,
                r.r#type,
                r.total_ttc,
                r.created_at,
                r.previous_hash,
                r.hash,
            )
        })
        .collect();

    let count = crate::nf525::chain::verify_chain(&chain)
        .map_err(|seq| format!("Chaîne brisée à la transaction n°{}", seq))?;

    crate::nf525::cloture::verify_clotures(pool)
        .await?
        .map_err(|seq| format!("Chaîne brisée à la clôture Z n°{}", seq))?;

    Ok(count)
}

/// Enregistre un duplicata (réédition) d'un ticket et le trace au journal NF525.
#[tauri::command]
pub async fn create_duplicata(
    state: State<'_, AppState>,
    transaction_id: String,
    canal: String,
) -> Result<crate::nf525::duplicata::Duplicata, String> {
    crate::nf525::duplicata::emettre_duplicata(state.db.as_ref(), &transaction_id, &canal).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use sqlx::sqlite::SqlitePoolOptions;

    async fn test_pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("src/db/migrations")
            .run(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO sessions (id) VALUES ('s1')")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO products (id, name, price_ttc, price_ht, tva_rate_id, track_stock, stock_qty)
             VALUES ('p1', 'Croissant', 120, 109, (SELECT MIN(id) FROM tva_rates), 1, 3)",
        )
        .execute(&pool)
        .await
        .unwrap();
        pool
    }

    fn ligne(qty: i64) -> CartLineInput {
        CartLineInput {
            product_id: Some("p1".into()),
            product_name: "Croissant".into(),
            product_sku: None,
            quantity: qty,
            unit_price_ttc: 120,
            unit_price_ht: 109,
            tva_rate_pct: 1000,
            discount_ttc: 0,
        }
    }

    fn cb(amount: i64) -> Vec<PaymentInput> {
        vec![PaymentInput {
            method: "CB".into(),
            amount,
            cash_given: None,
            reference: None,
        }]
    }

    async fn vente(pool: &SqlitePool, lines: &[CartLineInput]) -> Result<TransactionFull, String> {
        let total: i64 = lines.iter().map(|l| l.unit_price_ttc * l.quantity).sum();
        record_transaction(pool, "s1", "VENTE", lines, &cb(total), 0, None).await
    }

    async fn compte(pool: &SqlitePool, table: &str) -> i64 {
        sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
            .fetch_one(pool)
            .await
            .unwrap()
    }

    async fn stock(pool: &SqlitePool) -> i64 {
        sqlx::query_scalar("SELECT stock_qty FROM products WHERE id = 'p1'")
            .fetch_one(pool)
            .await
            .unwrap()
    }

    async fn chaine(pool: &SqlitePool) -> Result<usize, i64> {
        let rows: Vec<(i64, String, i64, String, Option<String>, String)> = sqlx::query_as(
            "SELECT sequence_no, type, total_ttc, created_at, previous_hash, hash
             FROM transactions ORDER BY sequence_no",
        )
        .fetch_all(pool)
        .await
        .unwrap();
        crate::nf525::chain::verify_chain(&rows)
    }

    #[tokio::test]
    async fn vente_enregistree_et_chainee() {
        let pool = test_pool().await;
        let t1 = vente(&pool, &[ligne(1)]).await.unwrap();
        let t2 = vente(&pool, &[ligne(2)]).await.unwrap();

        assert_eq!(t1.transaction.sequence_no, 1);
        assert_eq!(t2.transaction.sequence_no, 2);
        assert_eq!(t2.transaction.total_ttc, 240);
        assert_eq!(stock(&pool).await, 0);
        assert_eq!(compte(&pool, "payments").await, 2);
        assert_eq!(chaine(&pool).await, Ok(2));
    }

    #[tokio::test]
    async fn stock_insuffisant_n_ecrit_rien() {
        let pool = test_pool().await;
        vente(&pool, &[ligne(1)]).await.unwrap();

        // 2 + 1 sur deux lignes du même produit : 3 demandés, 2 disponibles.
        let err = vente(&pool, &[ligne(2), ligne(1)]).await.unwrap_err();
        assert!(err.contains("Stock insuffisant"), "{err}");

        assert_eq!(compte(&pool, "transactions").await, 1);
        assert_eq!(compte(&pool, "transaction_lines").await, 1);
        assert_eq!(stock(&pool).await, 2);
        assert_eq!(chaine(&pool).await, Ok(1));
    }

    #[tokio::test]
    async fn session_fermee_refusee() {
        let pool = test_pool().await;
        crate::nf525::cloture::cloturer_session(&pool, "s1")
            .await
            .unwrap();

        let err = vente(&pool, &[ligne(1)]).await.unwrap_err();
        assert!(err.contains("pas ouverte"), "{err}");

        let err = record_transaction(&pool, "inconnue", "VENTE", &[ligne(1)], &cb(120), 0, None)
            .await
            .unwrap_err();
        assert!(err.contains("pas ouverte"), "{err}");

        assert_eq!(compte(&pool, "transactions").await, 0);
        assert_eq!(stock(&pool).await, 3);
    }
}
