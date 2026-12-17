use knowledge_graph_notes_lib::rag::embedding::{
    EmbeddingEngine, LocalOnnxEngine, LocalOnnxEngineOptions, l2_norm,
};
use knowledge_graph_notes_lib::rag::model_dir::resolve_model_dir_from_env;

fn cosine(left: &[f32], right: &[f32]) -> f32 {
    let dot: f32 = left.iter().zip(right).map(|(l, r)| l * r).sum();
    dot / (l2_norm(left) * l2_norm(right))
}

#[test]
#[ignore = "需要本地模型：设置 KGN_EMBEDDING_MODEL_DIR 后运行 cargo test --test embedding_model_smoke -- --ignored --nocapture"]
fn bge_small_zh_v1_5_offline_embedding_smoke() {
    let resolved = resolve_model_dir_from_env(None, None)
        .expect("未找到本地模型，请设置 KGN_EMBEDDING_MODEL_DIR");
    let dir = resolved.path.display();
    println!("model_dir={dir} source={}", resolved.source.as_str());

    let mut engine = LocalOnnxEngine::new(LocalOnnxEngineOptions::new("bge-small-zh-v1.5", 512));
    let texts = [
        "数据结构中的链表通过指针连接节点，插入和删除只需要修改相邻节点的指针。",
        "顺序表使用连续内存存储元素，按下标访问很快，但中间插入需要移动大量元素。",
        "今天天气很好，适合去公园散步。",
    ];
    let vectors = engine.embed_batch(&texts).expect("中文文本向量化失败");
    assert_eq!(vectors.len(), texts.len());

    for (index, vector) in vectors.iter().enumerate() {
        assert_eq!(vector.len(), 512, "第 {index} 条向量维度应为 512");
        let length = l2_norm(vector);
        assert!(
            (length - 1.0).abs() < 1e-4,
            "第 {index} 条向量应完成 L2 归一化，实际范数 {length}"
        );
        assert!(vector.iter().all(|value| value.is_finite()));
    }

    let related = cosine(&vectors[0], &vectors[1]);
    let unrelated = cosine(&vectors[0], &vectors[2]);
    println!("cos(linked_list, array_list)={related:.6}");
    println!("cos(linked_list, weather)={unrelated:.6}");
    assert!(
        related > unrelated + 0.1,
        "相关中文句的余弦相似度应明显高于无关句：related={related}, unrelated={unrelated}"
    );

    let single = engine.embed_query(texts[0]).expect("单条查询向量化失败");
    let batch_delta = vectors[0]
        .iter()
        .zip(&single)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f32, f32::max);
    assert!(
        batch_delta < 1e-4,
        "批量与单条查询向量不一致：max_delta={batch_delta}"
    );
}
