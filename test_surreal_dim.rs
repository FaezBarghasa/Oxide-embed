use surrealdb::engine::local::Mem;
use surrealdb::Surreal;

#[tokio::main]
async fn main() {
    let db = Surreal::new::<Mem>(()).await.unwrap();
    db.use_ns("test").use_db("test").await.unwrap();
    let schema = r#"
        DEFINE TABLE chunk SCHEMAFULL;
        DEFINE FIELD embedding ON chunk TYPE option<array<float>>;
        DEFINE INDEX chunk_vector_idx ON chunk FIELDS embedding HNSW DIMENSION 1024 DIST COSINE;
    "#;
    db.query(schema).await.unwrap().check().unwrap();

    let emb_1024 = vec![0.1f32; 1024];
    let sql = "CREATE chunk CONTENT { embedding: $emb };";
    let res = db.query(sql).bind(("emb", emb_1024)).await.unwrap().check();
    println!("Insert 1024: {:?}", res);

    let emb_768 = vec![0.1f32; 768];
    let res2 = db.query(sql).bind(("emb", emb_768)).await.unwrap().check();
    println!("Insert 768 into 1024 HNSW: {:?}", res2);
}
