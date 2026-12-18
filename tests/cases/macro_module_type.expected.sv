module m;
  `PICOSOC_MEM #(
    .WORDS(MEM_WORDS)
  ) memory (
    .clk (clk),
    .wen ((iomem_valid && !iomem_ready) ? iomem_wstrb : 4'b0)
  );
  `PICORV32_REGS cpuregs (
    .clk (clk),
    .wen (wen)
  );
endmodule
