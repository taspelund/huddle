module gen #(
  parameter N    = 4,
  parameter MODE = 0
) (
  input  logic [N-1:0] a,
  output logic [N-1:0] y
);
  genvar i;
  generate
    for (i = 0; i < N; i = i + 1) begin : g_bit
      assign y[i] = ~a[i];
    end
  endgenerate

  for (genvar j = 0; j < N; j++) begin : g_flop
    always_ff @(posedge clk) r[j] <= a[j];
  end

  if (MODE == 0) begin : g_mode0
    assign z = 1'b0;
  end else if (MODE == 1) begin : g_mode1
    assign z = 1'b1;
  end else begin : g_other
    assign z = a[0];
  end

  case (MODE)
    0: begin : g_c0
      assign w = 0;
    end
    default: begin : g_cd
      assign w = 1;
    end
  endcase

  for (genvar r = 0; r < 2; r++) begin : g_row
    for (genvar c = 0; c < 2; c++) begin : g_col
      leaf u_leaf (
        .x(grid[r][c])
      );
    end
  end
endmodule
